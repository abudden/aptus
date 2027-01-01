#include "files.h"

#include <QApplication>
#include <QClipboard>
#include <QDateTime>
#include <QKeyEvent>
#include <QLocale>
#include <QMimeData>
#include <QMimeDatabase>

#include "theme.h"
#include "window.h"

namespace aptus {

namespace {

constexpr const char *URIS = "text/uri-list";
/// The forms that say whether the files were cut.  They only differ in name.
constexpr const char *DESKTOP_FORMS[] = {"x-special/gnome-copied-files",
                                         "x-special/mate-copied-files"};
/// KDE keeps that apart.
constexpr const char *KDE_CUT = "application/x-kde-cutselection";

QByteArray bytes_of(rust::Str text) {
    return QByteArray(text.data(), static_cast<qsizetype>(text.size()));
}

rust::String text_from(const QByteArray &bytes) {
    // Other programs can put anything here, even what is not text.
    return to_rust(QString::fromUtf8(bytes));
}

constexpr int NOTHING = 0;
constexpr int MOVE = 2;

/// What dropping the files would do.
int action_for(const QDropEvent *event, const DropPlace &place) {
    const bool control = event->modifiers().testFlag(Qt::ControlModifier);
    const bool shift = event->modifiers().testFlag(Qt::ShiftModifier);
    const int action = drop_action(place.place, place.tab, place.row, control, shift);
    const bool can_move = event->possibleActions().testFlag(Qt::MoveAction);
    if ((action == MOVE) && (!can_move)) {
        // The other program only lets go of copies.
        return shift ? NOTHING : 1;
    }
    return action;
}

} // namespace

// ----- Dragging -----

bool files_entered(QDragEnterEvent *event) {
    if (!event->mimeData()->hasFormat(URIS)) {
        event->ignore();
        return false;
    }
    on_drag(text_from(event->mimeData()->data(URIS)));
    // Without this, no more events would follow.
    event->accept();
    return true;
}

bool files_moved(QDragMoveEvent *event, const DropPlace &place) {
    const int action = action_for(event, place);
    if (action == NOTHING) {
        event->setDropAction(Qt::IgnoreAction);
        event->ignore();
        return false;
    }
    // This is what the pointer shows.
    event->setDropAction((action == MOVE) ? Qt::MoveAction : Qt::CopyAction);
    event->accept();
    return true;
}

void files_dropped(QDropEvent *event, const DropPlace &place) {
    const int action = action_for(event, place);
    if (action == NOTHING) {
        event->ignore();
        return;
    }
    on_drop(place.place, place.tab, place.row, action);
    // Aptus does the moving itself.  If it said so, some programs would delete
    // the originals at once.
    event->setDropAction(Qt::CopyAction);
    event->accept();
}

// ----- The clipboard -----

void copy_files(rust::Str uris, rust::Str desktop_text, rust::Str plain_text, bool is_cut) {
    auto *data = new QMimeData();
    data->setData(URIS, bytes_of(uris));
    for (const char *form : DESKTOP_FORMS) {
        data->setData(form, bytes_of(desktop_text));
    }
    data->setData(KDE_CUT, is_cut ? "1" : "0");
    data->setText(to_qt(plain_text));
    QApplication::clipboard()->setMimeData(data);
}

void copy_text(rust::Str text) { QApplication::clipboard()->setText(to_qt(text)); }

void clear_clipboard() { QApplication::clipboard()->clear(); }

bool clipboard_has_files() {
    const QMimeData *data = QApplication::clipboard()->mimeData();
    return data && (data->hasFormat(URIS) || data->hasFormat(DESKTOP_FORMS[0]));
}

rust::String clipboard_files() {
    const QMimeData *data = QApplication::clipboard()->mimeData();
    if (!data) {
        return rust::String();
    }
    for (const char *form : DESKTOP_FORMS) {
        if (data->hasFormat(form)) {
            return text_from(data->data(form));
        }
    }
    const QByteArray first = (data->data(KDE_CUT) == "1") ? "cut\n" : "copy\n";
    return text_from(first + data->data(URIS));
}

// ----- Typing a name -----

namespace {
/// The one on screen, as there is never more than one.
QPointer<NameBox> current_box;
} // namespace

NameBox::NameBox(const QString &name, int selected, QWidget *parent) : QLineEdit(name, parent) {
    setSelection(0, selected);
    current_box = this;
}

void NameBox::leave() {
    has_left_ = true;
    hide();
    deleteLater();
}

void NameBox::keyPressEvent(QKeyEvent *event) {
    if ((event->key() == Qt::Key_Return) || (event->key() == Qt::Key_Enter)) {
        // It stays open if the name is not allowed.
        on_name(to_rust(text()), false);
    } else if (event->key() == Qt::Key_Escape) {
        end_editing();
    } else {
        QLineEdit::keyPressEvent(event);
    }
}

void NameBox::focusOutEvent(QFocusEvent *event) {
    QLineEdit::focusOutEvent(event);
    // The box's own right-click menu takes the keyboard too.
    if ((!has_left_) && (event->reason() != Qt::PopupFocusReason)) {
        const rust::String name = to_rust(text());
        leave();
        on_name(name, true);
    }
}

void end_editing() {
    if (current_box && (!current_box->has_left_)) {
        // The box is in the area that scrolls, which the list or tree owns.
        QWidget *owner = current_box->parentWidget()->parentWidget();
        // Hiding something that has the keyboard would give that to whatever
        // comes next in the window, so move it first.
        current_box->has_left_ = true;
        owner->setFocus();
        current_box->leave();
    }
}

// ----- Information -----

rust::String local_time() {
    return to_rust(QDateTime::currentDateTime().toString("yyyy-MM-ddTHH:mm:ss"));
}

rust::String time_text(std::int64_t seconds) {
    const QDateTime time = QDateTime::fromSecsSinceEpoch(seconds);
    return to_rust(QLocale::system().toString(time.date(), QLocale::ShortFormat) + " " +
                   time.time().toString("HH:mm"));
}

rust::Vec<rust::String> mime_types(rust::Str path, bool looks_inside) {
    const QMimeDatabase database;
    QMimeType type;
    if (looks_inside) {
        type = database.mimeTypeForFile(to_qt(path));
    } else {
        const QList<QMimeType> types = database.mimeTypesForFileName(to_qt(path));
        if (!types.isEmpty()) {
            type = types.first();
        }
    }
    rust::Vec<rust::String> result;
    if (!type.isValid()) {
        return result;
    }
    // Programs may know the type by an older name, or only know the type that
    // it is a special case of.
    for (const QString &name : QStringList(type.name()) + type.aliases() + type.allAncestors()) {
        // Everything is a special case of this.
        if (name != "application/octet-stream") {
            result.push_back(to_rust(name));
        }
    }
    return result;
}

rust::String type_name(rust::Str name) {
    const QMimeType type =
        QMimeDatabase().mimeTypeForFile(to_qt(name), QMimeDatabase::MatchExtension);
    return to_rust(type.isDefault() ? words("type.file") : type.comment());
}

} // namespace aptus
