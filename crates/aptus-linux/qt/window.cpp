#include "window.h"

#include <QApplication>
#include <QCheckBox>
#include <QClipboard>
#include <QCloseEvent>
#include <QDialog>
#include <QDialogButtonBox>
#include <QFontDatabase>
#include <QHBoxLayout>
#include <QKeyEvent>
#include <QLabel>
#include <QLineEdit>
#include <QMenu>
#include <QListWidget>
#include <QMenuBar>
#include <QMessageBox>
#include <QPainter>
#include <QPlainTextEdit>
#include <QPointer>
#include <QProgressDialog>
#include <QPushButton>
#include <QScreen>
#include <QShortcut>
#include <QSplitter>
#include <QStackedLayout>
#include <QTimer>
#include <QToolButton>
#include <QVBoxLayout>
#include <QWindow>

#include "aptus-linux/src/bridge.rs.h"
#include "files.h"
#include "list.h"
#include "tabs.h"
#include "theme.h"
#include "tree.h"

namespace aptus {

namespace {

/// The address box, in which Tab completes names.
class Address : public QLineEdit {
  public:
    using QLineEdit::QLineEdit;

  protected:
    bool event(QEvent *event) override {
        if (event->type() == QEvent::KeyPress) {
            const auto *key = static_cast<QKeyEvent *>(event);
            if ((key->key() == Qt::Key_Tab) && (key->modifiers() == Qt::NoModifier)) {
                on_address_tab(address_text());
                return true;
            }
            if (key->key() == Qt::Key_Escape) {
                on_address_left();
                return true;
            }
        }
        return QLineEdit::event(event);
    }

    void focusInEvent(QFocusEvent *event) override {
        QLineEdit::focusInEvent(event);
        // As in a web browser, the first click selects everything.
        QTimer::singleShot(0, this, &QLineEdit::selectAll);
    }
};

/// The main window and its parts.
class Window : public QWidget {
  public:
    Window();

    QMenuBar *bar;
    std::vector<QToolButton *> buttons;
    Address *address;
    Tabs *tabs;
    QSplitter *splitter;
    Tree *tree;
    QWidget *files;
    List *list;
    QWidget *explanation;
    QLabel *explanation_title, *explanation_place, *explanation_advice;
    QPushButton *nearest, *retry;
    QLabel *status;
    QTimer timer;
    /// The width of the tree while it is hidden, so that it can come back.
    int tree_width = 260;

    int shown_tree_width() const { return tree->isVisible() ? tree->width() : tree_width; }

  protected:
    void closeEvent(QCloseEvent *event) override {
        event->accept();
        on_closing();
    }

    void changeEvent(QEvent *event) override {
        QWidget::changeEvent(event);
        if ((event->type() == QEvent::ActivationChange) && isActiveWindow()) {
            on_activated();
        }
    }

    void mousePressEvent(QMouseEvent *event) override {
        // The extra buttons on some mice.
        if (event->button() == Qt::BackButton) {
            on_command("back", "");
        } else if (event->button() == Qt::ForwardButton) {
            on_command("forward", "");
        }
    }

  private:
    QLayout *create_toolbar();
    void create_files();
    void create_shortcuts();
};

QPointer<Window> window;
QPointer<QMenu> popup;

QKeySequence sequence_of(QString keys) {
    // Qt has two names for two keys, and calls one of them by another name.
    keys.replace("Delete", "Del").replace("Escape", "Esc").replace("Enter", "Return");
    return QKeySequence(keys);
}

/// Adds the items to a menu, including any submenus.
void fill(QMenu *menu, rust::Slice<const MenuLook> items, bool is_bar) {
    std::vector<QMenu *> open = {menu};
    for (const MenuLook &item : items) {
        QMenu *current = open.back();
        // The first letter chooses the item.  An ampersand in the text itself
        // has to be doubled, or it would mark the next letter instead.
        QString text = "&" + to_qt(item.text).replace("&", "&&");
        switch (item.kind) {
        case MenuPart::Line:
            current->addSeparator();
            break;
        case MenuPart::Start:
            open.push_back(current->addMenu(text));
            break;
        case MenuPart::End:
            open.pop_back();
            break;
        default: {
            if (!item.shortcut.empty()) {
                // Only for show: the window itself handles the keys.
                text += "\t" + to_qt(item.shortcut);
            }
            QAction *action = current->addAction(text);
            action->setEnabled(item.is_enabled);
            if (item.has_tick) {
                action->setCheckable(true);
                action->setChecked(item.is_ticked);
            }
            if (!item.icon.empty()) {
                const QString name = to_qt(item.icon);
                action->setIcon(item.is_program ? program_icon(name) : icon(name));
                action->setIconVisibleInMenu(true);
            }
            const int number = item.number;
            // Wait until the menu has gone, in case the command asks something.
            QObject::connect(
                action, &QAction::triggered, window, [=] { on_menu_choice(number, is_bar); },
                Qt::QueuedConnection);
        }
        }
    }
}

Window::Window() {
    auto *layout = new QVBoxLayout(this);
    layout->setContentsMargins(0, 0, 0, 0);
    layout->setSpacing(0);

    bar = new QMenuBar(this);
    int position = 0;
    for (const rust::String &title : menu_titles()) {
        // The first letter opens the menu along with Alt.
        QMenu *menu = bar->addMenu("&" + to_qt(title));
        const int index = position++;
        connect(menu, &QMenu::aboutToShow, this, [menu, index] {
            menu->clear();
            const rust::Vec<MenuLook> items = bar_menu(index);
            fill(menu, {items.data(), items.size()}, true);
        });
    }
    layout->addWidget(bar);
    layout->addLayout(create_toolbar());

    tabs = new Tabs(this);
    layout->addWidget(tabs);

    splitter = new QSplitter(Qt::Horizontal, this);
    splitter->setHandleWidth(4);
    splitter->setChildrenCollapsible(false);
    tree = new Tree(splitter);
    tree->setMinimumWidth(80);
    create_files();
    splitter->addWidget(tree);
    splitter->addWidget(files);
    splitter->setStretchFactor(0, 0);
    splitter->setStretchFactor(1, 1);
    connect(splitter, &QSplitter::splitterMoved, this, [] { report_layout(); });
    layout->addWidget(splitter, 1);

    status = new QLabel(this);
    status->setContentsMargins(8, 3, 8, 3);
    status->setTextFormat(Qt::PlainText);
    // A long message must not make the window wider.
    status->setSizePolicy(QSizePolicy::Ignored, QSizePolicy::Fixed);
    layout->addWidget(status);

    timer.setSingleShot(true);
    connect(&timer, &QTimer::timeout, this, [] { on_timer(); });
    create_shortcuts();
}

QLayout *Window::create_toolbar() {
    auto *row = new QHBoxLayout();
    row->setContentsMargins(6, 2, 6, 4);
    row->setSpacing(4);
    constexpr int BUTTONS = 5;
    for (int index = 0; index < BUTTONS; ++index) {
        auto *button = new QToolButton(this);
        button->setFocusPolicy(Qt::NoFocus);
        button->setIconSize(QSize(18, 18));
        connect(button, &QToolButton::clicked, this, [button] {
            const QByteArray command = button->property("command").toByteArray();
            on_command(command.constData(), "");
        });
        row->addWidget(button);
        buttons.push_back(button);
    }
    address = new Address(this);
    connect(address, &QLineEdit::returnPressed, this, [] { on_address(address_text()); });
    row->addWidget(address, 1);
    return row;
}

void Window::create_files() {
    files = new QWidget(splitter);
    auto *stack = new QStackedLayout(files);
    list = new List(files);
    stack->addWidget(list);

    explanation = new QWidget(files);
    explanation->setBackgroundRole(QPalette::Base);
    explanation->setAutoFillBackground(true);
    auto *lines = new QVBoxLayout(explanation);
    lines->setContentsMargins(24, 24, 24, 24);
    lines->setSpacing(6);
    for (QLabel **label : {&explanation_title, &explanation_place, &explanation_advice}) {
        *label = new QLabel(explanation);
        (*label)->setTextFormat(Qt::PlainText);
        (*label)->setSizePolicy(QSizePolicy::Ignored, QSizePolicy::Fixed);
        lines->addWidget(*label);
    }
    auto *choices = new QHBoxLayout();
    nearest = new QPushButton(explanation);
    retry = new QPushButton(explanation);
    connect(nearest, &QPushButton::clicked, this, [] { on_list("nearest", -1); });
    connect(retry, &QPushButton::clicked, this, [] { on_list("retry", -1); });
    choices->addWidget(nearest);
    choices->addWidget(retry);
    choices->addStretch();
    lines->addLayout(choices);
    lines->addStretch();
    stack->addWidget(explanation);
}

void Window::create_shortcuts() {
    for (const Keys &keys : shortcuts()) {
        const std::string command(keys.command);
        const QKeySequence sequence = sequence_of(to_qt(keys.keys));
        std::vector<QKeySequence> sequences = {sequence};
        if (keys.keys == "Enter" || to_qt(keys.keys).endsWith("+Enter")) {
            // The one beside the numbers is a different key.
            sequences.push_back(QKeySequence(to_qt(keys.keys)));
        }
        for (const QKeySequence &each : sequences) {
            if (!keys.is_for_lists) {
                auto *shortcut = new QShortcut(each, this);
                connect(shortcut, &QShortcut::activated, this, [this, command] {
                    on_command(command, tree->hasFocus() ? tree->chosen() : rust::String());
                });
                continue;
            }
            auto *in_list = new QShortcut(each, list);
            in_list->setContext(Qt::WidgetShortcut);
            connect(in_list, &QShortcut::activated, this, [command] { on_command(command, ""); });
            // The tree has its own meaning for Enter.
            if (command != "open") {
                auto *in_tree = new QShortcut(each, tree);
                in_tree->setContext(Qt::WidgetShortcut);
                connect(in_tree, &QShortcut::activated, this,
                        [this, command] { on_command(command, tree->chosen()); });
            }
        }
    }
}

} // namespace

/// Tells the Rust part about sizes that the user has chosen.
void report_layout() {
    const auto columns = window->list->columns();
    on_layout(window->shown_tree_width(), {columns.data(), columns.size()});
}

// ----- The program as a whole -----

void start(rust::Slice<const std::uint8_t> regular, rust::Slice<const std::uint8_t> bold,
           rust::Slice<const std::uint8_t> condensed,
           rust::Slice<const std::uint8_t> condensed_bold) {
    static int count = 1;
    static char name[] = "aptus";
    static char *arguments[] = {name, nullptr};
    // The desktop matches windows to programs by this name.
    QGuiApplication::setDesktopFileName("aptus-explorer");
    new QApplication(count, arguments);
    QApplication::setStyle("Fusion");
    for (const auto &font : {regular, bold, condensed, condensed_bold}) {
        QFontDatabase::addApplicationFontFromData(
            QByteArray::fromRawData(reinterpret_cast<const char *>(font.data()),
                                    static_cast<qsizetype>(font.size())));
    }
    choose_icon_theme();
    // Changes to files carry on after the window is closed.
    QApplication::setQuitOnLastWindowClosed(false);
}

void create_window(rust::Slice<const std::uint8_t> picture, WindowPlace place,
                   std::int32_t tree_width, rust::Slice<const std::int32_t> columns) {
    QPixmap image;
    image.loadFromData(picture.data(), static_cast<uint>(picture.size()));
    QApplication::setWindowIcon(QIcon(image));
    window = new Window();
    window->tree_width = qMax(80, tree_width);
    if (place.width > 0) {
        const QRect area(place.left, place.top, place.width, place.height);
        window->resize(area.size());
        // The screen that it was on may have gone.
        for (const QScreen *screen : QGuiApplication::screens()) {
            if (screen->availableGeometry().intersected(area).width() > 100) {
                window->move(area.topLeft());
                break;
            }
        }
        if (place.is_maximised) {
            window->setWindowState(Qt::WindowMaximized);
        }
    } else {
        window->resize(1100, 680);
    }
    window->splitter->setSizes({window->tree_width, window->width() - window->tree_width});
    window->list->set_columns(columns);
    QObject::connect(QApplication::clipboard(), &QClipboard::dataChanged, window, [] {
        // Aptus itself put it there, which it knows already.
        if (!QApplication::clipboard()->ownsClipboard()) {
            on_clipboard();
        }
    });
}

void show_window() { window->show(); }

void run() { QApplication::exec(); }

void quit() { window->close(); }

void stop() { QApplication::quit(); }

void wake() { QMetaObject::invokeMethod(qApp, [] { on_wake(); }, Qt::QueuedConnection); }

void set_timer(std::int32_t milliseconds) {
    if (window) {
        window->timer.start(milliseconds);
    }
}

void come_forward(rust::Str token) {
    if (!token.empty()) {
        // Wayland only lets a window come forward if it can show that the user
        // asked for it.  Qt takes the proof from here.
        qputenv("XDG_ACTIVATION_TOKEN",
                QByteArray(token.data(), static_cast<qsizetype>(token.size())));
    }
    if (window->isMinimized()) {
        window->setWindowState(window->windowState() & ~Qt::WindowMinimized);
    }
    window->show();
    window->raise();
    window->activateWindow();
}

WindowPlace window_place() {
    const QRect area = window->normalGeometry();
    const bool is_maximised = window->isMaximized();
    // The corner of the frame, as moving the window there expects.
    const QPoint corner = is_maximised ? area.topLeft() : window->pos();
    return {corner.x(), corner.y(), area.width(), area.height(), is_maximised};
}

// ----- The parts of the window -----

void show_title(rust::Str text) { window->setWindowTitle(to_qt(text)); }

void show_buttons(rust::Slice<const Button> buttons) {
    for (std::size_t index = 0; index < buttons.size(); ++index) {
        QToolButton *button = window->buttons.at(index);
        button->setProperty("command", QByteArray(buttons[index].command.data(),
                                                  qsizetype(buttons[index].command.size())));
        button->setIcon(icon(to_qt(buttons[index].icon)));
        button->setToolTip(to_qt(buttons[index].tip));
        button->setEnabled(buttons[index].is_enabled);
    }
}

void show_address(rust::Str text) {
    const QString wanted = to_qt(text);
    if (window->address->text() != wanted) {
        window->address->setText(wanted);
    }
}

rust::String address_text() {
    const QByteArray text = window->address->text().toUtf8();
    return rust::String(text.constData(), static_cast<std::size_t>(text.size()));
}

bool address_has_focus() { return window->address->hasFocus(); }

void edit_address() {
    window->address->setFocus(Qt::ShortcutFocusReason);
    window->address->selectAll();
}

void show_tabs(rust::Slice<const TabLook> tabs, std::int32_t active) {
    window->tabs->set_tabs(tabs, active);
}

void show_tree(rust::Slice<const TreeLook> rows, bool is_visible, bool pins_stay, bool reveal) {
    Tree *tree = window->tree;
    if (is_visible != (!tree->isHidden())) {
        if (is_visible) {
            tree->show();
            window->splitter->setSizes(
                {window->tree_width, window->splitter->width() - window->tree_width});
        } else {
            window->tree_width = tree->width();
            tree->hide();
            if (!window->address->hasFocus()) {
                focus_list();
            }
        }
    }
    tree->set_rows(rows, pins_stay, reveal);
}

void show_list(rust::Box<ListData> list, const ListState &state, std::int32_t sort_column,
               bool descending) {
    window->list->show_files(std::move(list), state, sort_column, descending);
}

void show_explanation(const Explanation &explanation) {
    window->explanation_title->setText(to_qt(explanation.title));
    window->explanation_place->setText(to_qt(explanation.place));
    window->explanation_advice->setText(to_qt(explanation.advice));
    window->nearest->setText(to_qt(explanation.nearest));
    window->retry->setText(to_qt(explanation.retry));
    static_cast<QStackedLayout *>(window->files->layout())->setCurrentWidget(window->explanation);
}

void hide_explanation() {
    static_cast<QStackedLayout *>(window->files->layout())->setCurrentWidget(window->list);
}

ListState list_state() { return window->list->state(); }

void select_rows(rust::Slice<const std::int32_t> rows) {
    window->list->select(rows);
    if (!rows.empty()) {
        window->list->go_to(rows[0]);
    }
}

void focus_list() { window->list->setFocus(); }

void show_cut(rust::Slice<const std::int32_t> rows) { window->list->show_cut(rows); }

void show_status(rust::Str text, bool is_warning) {
    QPalette palette = QApplication::palette();
    if (is_warning) {
        palette.setColor(QPalette::WindowText, colours().pin);
    }
    window->status->setPalette(palette);
    window->status->setText(to_qt(text));
}

// ----- Asking the user -----

void show_menu(rust::Slice<const MenuLook> items) {
    if (popup) {
        popup->close();
    }
    popup = new QMenu(window);
    popup->setAttribute(Qt::WA_DeleteOnClose);
    fill(popup, items, false);
    QObject::connect(popup, &QMenu::aboutToHide, window, [] {
        // The choice, if there is one, only arrives after this.
        QTimer::singleShot(50, window, [] {
            // Another menu may have opened instead.
            if ((!popup) || (!popup->isVisible())) {
                on_menu_closed();
            }
        });
    });
    QPoint place = QCursor::pos();
    if (!window->frameGeometry().contains(place)) {
        // It was opened with the keyboard while the pointer was elsewhere.
        place = window->list->viewport()->mapToGlobal(QPoint(20, 20));
    }
    popup->popup(place);
}

void edit_tab(std::int32_t index, rust::Str text) { window->tabs->edit(index, to_qt(text)); }

void edit_name(rust::Str tree_place, rust::Str name, std::int32_t selected) {
    if (tree_place.empty()) {
        window->list->edit(to_qt(name), selected);
    } else {
        window->tree->edit(tree_place, to_qt(name), selected);
    }
}

void show_report(std::int32_t number, rust::Str title, rust::Str text) {
    auto *dialog = new QDialog(window);
    dialog->setAttribute(Qt::WA_DeleteOnClose);
    dialog->setWindowTitle(to_qt(title));
    auto *layout = new QVBoxLayout(dialog);
    auto *box = new QPlainTextEdit(to_qt(text), dialog);
    box->setObjectName(QString::number(number));
    box->setReadOnly(true);
    box->setTabStopDistance(box->fontMetrics().horizontalAdvance("n") * 24);
    layout->addWidget(box);
    auto *buttons = new QDialogButtonBox(QDialogButtonBox::Close, dialog);
    QObject::connect(buttons, &QDialogButtonBox::rejected, dialog, &QDialog::close);
    layout->addWidget(buttons);
    dialog->resize(600, (number == 0) ? 420 : 280);
    dialog->show();
}

bool update_report(std::int32_t number, rust::Str text) {
    auto *box = window->findChild<QPlainTextEdit *>(QString::number(number));
    if (!box) {
        return false;
    }
    box->setPlainText(to_qt(text));
    return true;
}

void ask(std::int32_t number, rust::Str title, rust::Str text,
         rust::Slice<const rust::String> buttons, rust::Str for_all) {
    // If the window has been closed, its questions must still be seen.
    auto *box = new QMessageBox(window->isVisible() ? window.data() : nullptr);
    box->setAttribute(Qt::WA_DeleteOnClose);
    box->setIcon(QMessageBox::Warning);
    box->setWindowTitle(to_qt(title));
    box->setTextFormat(Qt::PlainText);
    box->setText(to_qt(text));
    QPushButton *last = nullptr;
    for (std::size_t index = 0; index < buttons.size(); ++index) {
        // The first letter chooses the button.  They all have the same role so
        // that no desktop puts them in another order.
        const QString name = "&" + to_qt(buttons[index]);
        last = box->addButton(name, QMessageBox::ActionRole);
        last->setProperty("number", static_cast<int>(index));
        if (index == 0) {
            box->setDefaultButton(last);
        }
    }
    box->setEscapeButton(last);
    if (!for_all.empty()) {
        box->setCheckBox(new QCheckBox(to_qt(for_all), box));
    }
    QObject::connect(box, &QMessageBox::finished, box, [box, last, number] {
        const QAbstractButton *button = box->clickedButton() ? box->clickedButton() : last;
        const bool is_for_all = box->checkBox() && box->checkBox()->isChecked();
        on_answer(number, button->property("number").toInt(), is_for_all);
    });
    box->open();
}

void choose_program(rust::Str title, rust::Slice<const rust::String> names,
                    rust::Slice<const rust::String> icons, rust::Str always) {
    auto *dialog = new QDialog(window);
    dialog->setAttribute(Qt::WA_DeleteOnClose);
    dialog->setWindowTitle(to_qt(title));
    auto *layout = new QVBoxLayout(dialog);
    // Typing the start of a name goes to it.
    auto *programs = new QListWidget(dialog);
    for (std::size_t index = 0; index < names.size(); ++index) {
        QIcon picture = program_icon(to_qt(icons[index]));
        if (picture.isNull()) {
            picture = program_icon("application-x-executable");
        }
        new QListWidgetItem(picture, to_qt(names[index]), programs);
    }
    programs->setCurrentRow(0);
    layout->addWidget(programs);
    auto *is_always = new QCheckBox(to_qt(always), dialog);
    layout->addWidget(is_always);
    auto *buttons = new QDialogButtonBox(dialog);
    buttons->addButton(words("button.open"), QDialogButtonBox::AcceptRole);
    buttons->addButton(words("button.cancel"), QDialogButtonBox::RejectRole);
    layout->addWidget(buttons);
    QObject::connect(buttons, &QDialogButtonBox::accepted, dialog, &QDialog::accept);
    QObject::connect(buttons, &QDialogButtonBox::rejected, dialog, &QDialog::reject);
    QObject::connect(programs, &QListWidget::itemDoubleClicked, dialog, &QDialog::accept);
    QObject::connect(dialog, &QDialog::accepted, window, [programs, is_always] {
        if (programs->currentRow() >= 0) {
            on_program(programs->currentRow(), is_always->isChecked());
        }
    });
    dialog->resize(420, 480);
    dialog->open();
    programs->setFocus();
}

namespace {

/// The windows that show how far operations have got.
QHash<int, QProgressDialog *> &progress_windows() {
    static QHash<int, QProgressDialog *> windows;
    return windows;
}

} // namespace

void show_progress(std::int32_t number, rust::Str title, rust::Str name, std::int32_t permille) {
    QProgressDialog *&dialog = progress_windows()[number];
    if (!dialog) {
        // It belongs to no other window, so that it stays if Aptus is closed.
        dialog = new QProgressDialog();
        dialog->setWindowTitle(to_qt(title));
        dialog->setCancelButtonText(words("button.cancel"));
        dialog->setRange(0, 1000);
        dialog->setAutoClose(false);
        dialog->setAutoReset(false);
        dialog->setMinimumWidth(420);
        QObject::connect(dialog, &QProgressDialog::canceled, dialog,
                         [number] { on_cancel(number); });
        // Do not take the keyboard from whatever the user is doing now.
        dialog->setAttribute(Qt::WA_ShowWithoutActivating);
        dialog->show();
    }
    dialog->setLabelText(dialog->fontMetrics().elidedText(to_qt(name), Qt::ElideMiddle, 380));
    dialog->setValue(permille);
}

void hide_progress(std::int32_t number) {
    if (QProgressDialog *dialog = progress_windows().take(number)) {
        dialog->disconnect();
        dialog->hide();
        dialog->deleteLater();
    }
}

// ----- For the self-test -----

void process_events(std::int32_t milliseconds) {
    QEventLoop loop;
    QTimer::singleShot(milliseconds, &loop, &QEventLoop::quit);
    loop.exec();
}

void press_keys(rust::Str keys) {
    const QKeySequence sequence = sequence_of(to_qt(keys));
    QWidget *target = QApplication::focusWidget();
    if (!target) {
        return;
    }
    // Shortcuts are only noticed in events that come from the window system,
    // so look for one here.
    for (QShortcut *shortcut : window->findChildren<QShortcut *>()) {
        const bool is_usable =
            (shortcut->context() == Qt::WindowShortcut) || (shortcut->parent() == target);
        if (is_usable && (shortcut->key() == sequence)) {
            QMetaObject::invokeMethod(shortcut, "activated");
            return;
        }
    }
    const QKeyCombination key = sequence[0];
    const QString text = (key.keyboardModifiers() == Qt::NoModifier) && (key.key() < 0x80)
                             ? QString(QChar(key.key())).toLower()
                             : QString();
    for (const auto type : {QEvent::KeyPress, QEvent::KeyRelease}) {
        QKeyEvent event(type, key.key(), key.keyboardModifiers(), text);
        QApplication::sendEvent(target, &event);
    }
}

void type_address(rust::Str text) {
    edit_address();
    window->address->setText(to_qt(text));
}

bool save_picture(rust::Str path) { return window->grab().save(to_qt(path)); }

} // namespace aptus
