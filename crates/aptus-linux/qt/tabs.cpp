#include "tabs.h"

#include <QApplication>
#include <QHelpEvent>
#include <QKeyEvent>
#include <QMouseEvent>
#include <QPainter>
#include <QToolTip>

#include "files.h"
#include "theme.h"

namespace aptus {

namespace {
constexpr int NARROWEST = 44;
/// The space on either side of the contents of a tab.
constexpr int MARGIN = 5;
constexpr int ICON = 16;
/// The space for an icon and for the symbol of a locked tab.
constexpr int ICON_SPACE = 20;
constexpr int PIN_SPACE = 11;
/// The space between neighbouring tabs.
constexpr int GAP = 2;
/// The space before the first tab of each row.
constexpr int STRIP_MARGIN = 4;
constexpr int NEW_TAB_WIDTH = 26;
constexpr int CLOSE_WIDTH = 18;
/// How long to hold files over a tab to go to it.
constexpr int HOLD_MS = 700;
} // namespace

Tabs::Tabs(QWidget *parent) : QWidget(parent) {
    setMouseTracking(true);
    setAcceptDrops(true);
    QSizePolicy policy(QSizePolicy::Expanding, QSizePolicy::Fixed);
    policy.setHeightForWidth(true);
    setSizePolicy(policy);
}

void Tabs::set_tabs(rust::Slice<const TabLook> tabs, int active) {
    std::vector<TabLook> looks(tabs.begin(), tabs.end());
    if ((looks == tabs_) && (active == active_)) {
        return;
    }
    tabs_ = std::move(looks);
    active_ = active;
    layout_ = arrange(width(), most_rows());
    updateGeometry();
    update();
}

int Tabs::row_height() const { return fontMetrics().height() + 9; }

int Tabs::width_of(const TabLook &tab) const {
    const int title = fontMetrics().horizontalAdvance(to_qt(tab.title));
    const int pin = tab.is_locked ? PIN_SPACE : 0;
    return qMax(NARROWEST, title + ICON_SPACE + pin + (2 * MARGIN) + GAP);
}

std::vector<std::int32_t> Tabs::widths() const {
    std::vector<std::int32_t> result;
    for (const TabLook &tab : tabs_) {
        result.push_back(width_of(tab));
    }
    return result;
}

Tabs::Layout Tabs::arrange(int width, int most_rows) const {
    Layout layout;
    const std::vector<std::int32_t> widths = this->widths();
    const int available = qMax(1, width - STRIP_MARGIN - NEW_TAB_WIDTH);
    const auto places = arrange_tabs({widths.data(), widths.size()}, available);
    const int height = row_height();
    for (const TabPlace &place : places) {
        layout.tabs.emplace_back(STRIP_MARGIN + place.left, place.row * height, place.width, height);
        layout.rows = place.row + 1;
    }
    if (layout.rows > most_rows) {
        const int active_row = layout.tabs[active_].top() / height;
        layout.first_row = first_tab_row(active_row, layout.rows, most_rows);
        for (QRect &tab : layout.tabs) {
            tab.translate(0, -layout.first_row * height);
        }
        layout.rows = most_rows;
    }
    if (!layout.tabs.empty()) {
        const QRect &last = layout.tabs.back();
        layout.new_tab = QRect(last.left() + last.width(), last.top(), NEW_TAB_WIDTH, height);
    }
    return layout;
}

int Tabs::most_rows() const {
    // Leave at least half of the window for the files.
    const int height = window() ? window()->height() : 600;
    return qMax(1, (height / 2) / row_height());
}

int Tabs::heightForWidth(int width) const {
    return arrange(width, most_rows()).rows * row_height();
}

QSize Tabs::sizeHint() const { return QSize(600, heightForWidth(qMax(100, width()))); }

void Tabs::resizeEvent(QResizeEvent *) { layout_ = arrange(width(), most_rows()); }

int Tabs::tab_at(QPoint position) const {
    for (std::size_t index = 0; index < layout_.tabs.size(); ++index) {
        if (layout_.tabs[index].contains(position)) {
            return static_cast<int>(index);
        }
    }
    return -1;
}

bool Tabs::can_close(int index) const {
    return (index >= 0) && (tabs_.size() > 1) && (!tabs_[index].is_locked);
}

QRect Tabs::close_area(int index) const {
    const QRect tab = layout_.tabs[index];
    return QRect(tab.right() - GAP - CLOSE_WIDTH + 1, tab.top() + 2, CLOSE_WIDTH, tab.height() - 2);
}

void Tabs::paintEvent(QPaintEvent *) {
    const Colours &c = colours();
    QPainter painter(this);
    painter.fillRect(rect(), c.strip);
    const int hovered = tab_at(pointer_);
    for (std::size_t position = 0; position < tabs_.size(); ++position) {
        const int index = static_cast<int>(position);
        const TabLook &tab = tabs_[position];
        const QRect shape = layout_.tabs[position].adjusted(0, 0, -GAP, 0);
        const bool is_active = index == active_;
        const QColor fill = is_active ? c.background : ((index == hovered) ? c.hover : c.panel);
        painter.fillRect(shape, fill);
        if (is_active) {
            painter.fillRect(QRect(shape.left(), shape.top(), shape.width(), 2), c.heading);
        }
        const int middle = shape.center().y() + 1;
        int left = shape.left() + MARGIN;
        if (tab.is_locked) {
            draw_pin(painter, QPoint(left + 4, middle));
            left += PIN_SPACE;
        }
        icon(to_qt(tab.icon)).paint(&painter, left, middle - (ICON / 2), ICON, ICON);
        left += ICON_SPACE;
        // The line and the background show which tab is active.  Bold text
        // would make every tab wider.
        painter.setPen(c.text);
        const QRect space(left, shape.top() + 1, shape.right() - left - 2, shape.height() - 1);
        const QString title =
            fontMetrics().elidedText(to_qt(tab.title), Qt::ElideRight, space.width() + 2);
        painter.drawText(space, Qt::AlignVCenter | Qt::AlignLeft | Qt::TextDontClip, title);
        // The cross covers the end of the title, but only under the pointer,
        // so that tabs need no space for it.
        if ((index == hovered) && can_close(index) && (!is_dragging_)) {
            const QRect close = close_area(index);
            painter.fillRect(close, fill);
            draw_cross(painter, close, close.contains(pointer_));
        }
    }
    if (layout_.new_tab.contains(pointer_)) {
        painter.fillRect(layout_.new_tab, c.hover);
    }
    const QPoint middle = layout_.new_tab.center();
    painter.fillRect(QRect(middle.x() - 4, middle.y(), 9, 1), c.text);
    painter.fillRect(QRect(middle.x(), middle.y() - 4, 1, 9), c.text);
}

void Tabs::mousePressEvent(QMouseEvent *event) {
    const int index = tab_at(event->pos());
    if (event->button() == Qt::MiddleButton) {
        if (can_close(index)) {
            on_tab("close", index, 0);
        }
        return;
    }
    if (event->button() != Qt::LeftButton) {
        QWidget::mousePressEvent(event);
        return;
    }
    if (layout_.new_tab.contains(event->pos())) {
        on_tab("new", 0, 0);
    } else if (index >= 0) {
        pressed_close_ = can_close(index) && close_area(index).contains(event->pos());
        pressed_at_ = event->pos();
        dragged_ = index;
        if (!pressed_close_) {
            on_tab("activate", index, 0);
        }
    }
}

void Tabs::mouseMoveEvent(QMouseEvent *event) {
    pointer_ = event->pos();
    const int distance = (pointer_ - pressed_at_).manhattanLength();
    if ((dragged_ >= 0) && (!pressed_close_) && (distance >= QApplication::startDragDistance())) {
        is_dragging_ = true;
    }
    const int over = tab_at(pointer_);
    if (is_dragging_ && (over >= 0) && (over != dragged_)) {
        const std::vector<std::int32_t> widths = this->widths();
        const int available = qMax(1, width() - STRIP_MARGIN - NEW_TAB_WIDTH);
        const int row = layout_.first_row + (pointer_.y() / row_height());
        if (should_move_tab({widths.data(), widths.size()}, available, dragged_, over, row,
                            pointer_.x() - STRIP_MARGIN)) {
            const int from = dragged_;
            dragged_ = over;
            on_tab("move", from, over);
        }
    }
    update();
}

void Tabs::mouseReleaseEvent(QMouseEvent *event) {
    const int index = dragged_;
    const bool should_close = pressed_close_ && (index >= 0) && (tab_at(event->pos()) == index) &&
                              close_area(index).contains(event->pos());
    dragged_ = -1;
    is_dragging_ = false;
    pressed_close_ = false;
    if (should_close) {
        on_tab("close", index, 0);
    }
    update();
}

void Tabs::mouseDoubleClickEvent(QMouseEvent *event) {
    const bool is_empty = (tab_at(event->pos()) < 0) && (!layout_.new_tab.contains(event->pos()));
    if ((event->button() == Qt::LeftButton) && is_empty) {
        on_tab("new", 0, 0);
    } else {
        // Two quick clicks on a cross close two tabs.
        mousePressEvent(event);
    }
}

void Tabs::contextMenuEvent(QContextMenuEvent *event) {
    const int index = tab_at(event->pos());
    if (index >= 0) {
        on_tab("menu", index, 0);
    }
}

void Tabs::leaveEvent(QEvent *) {
    pointer_ = QPoint(-1, -1);
    update();
}

bool Tabs::event(QEvent *event) {
    if (event->type() == QEvent::ToolTip) {
        const auto *help = static_cast<QHelpEvent *>(event);
        const int index = tab_at(help->pos());
        if (index >= 0) {
            QToolTip::showText(help->globalPos(), to_qt(tabs_[index].tip), this,
                               layout_.tabs[index]);
        } else {
            QToolTip::hideText();
        }
        return true;
    }
    return QWidget::event(event);
}

// ----- Dropping files -----

void Tabs::dragEnterEvent(QDragEnterEvent *event) { files_entered(event); }

void Tabs::dragMoveEvent(QDragMoveEvent *event) {
    DropPlace place;
    pointer_ = event->position().toPoint();
    place.tab = tab_at(pointer_);
    if (place.tab != held_) {
        held_ = place.tab;
        hold_.start(HOLD_MS, this);
        update();
    }
    if (place.tab < 0) {
        event->ignore();
    } else {
        files_moved(event, place);
    }
}

void Tabs::timerEvent(QTimerEvent *event) {
    if (event->timerId() != hold_.timerId()) {
        QWidget::timerEvent(event);
        return;
    }
    hold_.stop();
    if (held_ >= 0) {
        on_tab("activate", held_, 0);
    }
}

void Tabs::dragLeaveEvent(QDragLeaveEvent *) {
    hold_.stop();
    held_ = -1;
    pointer_ = QPoint(-1, -1);
    update();
}

void Tabs::dropEvent(QDropEvent *event) {
    hold_.stop();
    held_ = -1;
    DropPlace place;
    place.tab = tab_at(event->position().toPoint());
    if (place.tab >= 0) {
        files_dropped(event, place);
    }
}

// ----- Editing a title -----

void Tabs::edit(int index, const QString &text) {
    if ((index < 0) || (index >= static_cast<int>(layout_.tabs.size()))) {
        return;
    }
    delete editor_;
    editor_ = new QLineEdit(text, this);
    QRect area = layout_.tabs[index].adjusted(0, 1, 0, -1);
    area.setWidth(qMax(area.width(), 160));
    editor_->setGeometry(area);
    editor_->installEventFilter(this);
    editor_->selectAll();
    editor_->show();
    editor_->setFocus();
}

bool Tabs::eventFilter(QObject *object, QEvent *event) {
    if (editor_ && (object == editor_)) {
        if (event->type() == QEvent::FocusOut) {
            finish_editing(true);
        } else if (event->type() == QEvent::KeyPress) {
            const int key = static_cast<QKeyEvent *>(event)->key();
            if ((key == Qt::Key_Return) || (key == Qt::Key_Enter) || (key == Qt::Key_Escape)) {
                finish_editing(key != Qt::Key_Escape);
                focus_list();
                return true;
            }
        }
    }
    return QWidget::eventFilter(object, event);
}

void Tabs::finish_editing(bool accept) {
    QLineEdit *editor = editor_;
    editor_ = nullptr;
    if (!editor) {
        return;
    }
    const QByteArray text = editor->text().toUtf8();
    editor->hide();
    // It is still in the middle of handling an event.
    editor->deleteLater();
    if (accept) {
        on_edited(rust::Str(text.constData(), static_cast<std::size_t>(text.size())));
    }
}

} // namespace aptus
