#include "tree.h"

#include <QContextMenuEvent>
#include <QHelpEvent>
#include <QKeyEvent>
#include <QMouseEvent>
#include <QPainter>
#include <QPainterPath>
#include <QScrollBar>
#include <QToolTip>

#include "theme.h"

namespace aptus {

namespace {
constexpr int INDENT = 14;
constexpr int ARROW_SPACE = 16;
constexpr int ICON = 16;
constexpr int ICON_SPACE = 21;
constexpr int MARGIN = 3;
/// The space around the line below the pinned folders.
constexpr int LINE_SPACE = 5;
} // namespace

Tree::Tree(QWidget *parent) : QAbstractScrollArea(parent) {
    setFrameShape(QFrame::NoFrame);
    setFocusPolicy(Qt::StrongFocus);
    setHorizontalScrollBarPolicy(Qt::ScrollBarAlwaysOff);
    viewport()->setMouseTracking(true);
    viewport()->setBackgroundRole(QPalette::Base);
}

int Tree::row_height() const { return qMax(ICON + 2, fontMetrics().height() + 3); }

int Tree::fixed_rows() const {
    if (!pins_stay_) {
        return 0;
    }
    int count = 0;
    while ((count < static_cast<int>(rows_.size())) && rows_[count].is_pinned) {
        ++count;
    }
    // Never use more than half the height, or the tree itself has no room.
    return qMin(count, (viewport()->height() / 2) / row_height());
}

int Tree::fixed_height() const {
    const int rows = fixed_rows();
    return (rows == 0) ? 0 : ((rows * row_height()) + LINE_SPACE);
}

void Tree::set_rows(rust::Slice<const TreeLook> rows, bool pins_stay, bool is_going) {
    std::vector<TreeLook> looks(rows.begin(), rows.end());
    if ((looks != rows_) || (pins_stay != pins_stay_)) {
        rows_ = std::move(looks);
        pins_stay_ = pins_stay;
        hovered_ = -1;
        update_scroll_bar();
        viewport()->update();
    }
    if (is_going) {
        // The keyboard follows, unless it is already at another place where
        // the same folder appears.
        const int chosen = chosen_row();
        if ((chosen >= 0) && (!rows_[chosen].is_current)) {
            chosen_ = rust::String();
        }
        for (std::size_t row = 0; row < rows_.size(); ++row) {
            if (rows_[row].is_current && (!rows_[row].is_pinned)) {
                // The same folder can be further up, for example as Documents.
                // Prefer one that is already on screen, so as not to move.
                const QRect area = area_of(static_cast<int>(row));
                if (viewport()->rect().contains(area) && (area.top() >= fixed_height())) {
                    return;
                }
            }
        }
        for (std::size_t row = 0; row < rows_.size(); ++row) {
            if (rows_[row].is_current && (!rows_[row].is_pinned)) {
                reveal(static_cast<int>(row));
                return;
            }
        }
    }
}

void Tree::update_scroll_bar() {
    const int visible = viewport()->height() - fixed_height();
    const int total = (static_cast<int>(rows_.size()) - fixed_rows()) * row_height();
    verticalScrollBar()->setPageStep(visible);
    verticalScrollBar()->setSingleStep(row_height());
    verticalScrollBar()->setRange(0, qMax(0, total - visible));
}

void Tree::resizeEvent(QResizeEvent *) { update_scroll_bar(); }

QRect Tree::area_of(int row) const {
    const int height = row_height();
    const int fixed = fixed_rows();
    const int top = (row < fixed) ? (row * height)
                                  : (fixed_height() + ((row - fixed) * height) -
                                     verticalScrollBar()->value());
    return QRect(0, top, viewport()->width(), height);
}

int Tree::row_at(QPoint position) const {
    const int fixed = fixed_rows();
    int row = position.y() / row_height();
    if (position.y() < 0) {
        return -1;
    }
    if (row >= fixed) {
        const int below = position.y() - fixed_height();
        if (below < 0) {
            return -1;
        }
        row = fixed + ((below + verticalScrollBar()->value()) / row_height());
    }
    return (row < static_cast<int>(rows_.size())) ? row : -1;
}

QRect Tree::arrow_area(int row) const {
    const QRect area = area_of(row);
    // Make it easy to hit: everything to the left of the icon.
    return QRect(0, area.top(), MARGIN + (rows_[row].depth * INDENT) + ARROW_SPACE, area.height());
}

void Tree::reveal(int row) {
    if (row < fixed_rows()) {
        return;
    }
    const QRect area = area_of(row);
    QScrollBar *bar = verticalScrollBar();
    const int top = fixed_height();
    if (area.top() < top) {
        bar->setValue(bar->value() + area.top() - top);
    } else if (area.bottom() >= viewport()->height()) {
        // Show some of what follows too.
        const int extra = qMin((viewport()->height() - top) / 3, 6 * row_height());
        bar->setValue(bar->value() + area.bottom() - viewport()->height() + 1 + extra);
    }
}

void Tree::paintEvent(QPaintEvent *) {
    const Colours &c = colours();
    QPainter painter(viewport());
    painter.fillRect(viewport()->rect(), c.background);
    const int fixed = fixed_rows();
    const int keyboard = hasFocus() ? chosen_row() : -1;
    const auto draw = [&](int row) {
        const TreeLook &look = rows_[row];
        const QRect area = area_of(row);
        if ((area.bottom() < 0) || (area.top() > viewport()->height())) {
            return;
        }
        if (look.is_current) {
            painter.fillRect(area, c.selection);
        } else if (row == hovered_) {
            painter.fillRect(area, c.hover);
        }
        if (row == keyboard) {
            painter.setPen(QPen(c.faint_text, 1, Qt::DotLine));
            painter.drawRect(area.adjusted(0, 0, -1, -1));
        }
        int left = MARGIN + (look.depth * INDENT);
        const int middle = area.top() + (area.height() / 2);
        if (look.has_arrow) {
            painter.save();
            painter.setRenderHint(QPainter::Antialiasing);
            painter.setPen(QPen(c.faint_text, 1.3));
            const QPointF centre(left + 6.5, middle + 0.5);
            QPainterPath arrow;
            if (look.is_open) {
                arrow.moveTo(centre + QPointF(-3.5, -1.8));
                arrow.lineTo(centre + QPointF(0, 1.8));
                arrow.lineTo(centre + QPointF(3.5, -1.8));
            } else {
                arrow.moveTo(centre + QPointF(-1.8, -3.5));
                arrow.lineTo(centre + QPointF(1.8, 0));
                arrow.lineTo(centre + QPointF(-1.8, 3.5));
            }
            painter.drawPath(arrow);
            painter.restore();
        } else if (look.is_pinned) {
            draw_pin(painter, QPoint(left + 7, middle));
        }
        left += ARROW_SPACE;
        icon(to_qt(look.icon)).paint(&painter, left, middle - (ICON / 2), ICON, ICON);
        left += ICON_SPACE;
        painter.setPen(c.text);
        const QRect space(left, area.top(), qMax(0, area.right() - left), area.height());
        painter.drawText(
            space, Qt::AlignVCenter | Qt::AlignLeft,
            fontMetrics().elidedText(to_qt(look.name), Qt::ElideRight, space.width()));
    };
    for (int row = 0; row < fixed; ++row) {
        draw(row);
    }
    const int top = fixed_height();
    if (fixed > 0) {
        painter.fillRect(QRect(0, top - (LINE_SPACE / 2) - 1, viewport()->width(), 1), c.line);
    }
    painter.setClipRect(0, top, viewport()->width(), viewport()->height() - top);
    for (int row = fixed; row < static_cast<int>(rows_.size()); ++row) {
        draw(row);
    }
}

// ----- The mouse -----

void Tree::act(const char *action, int row) {
    // The rows may be replaced during the call.
    const rust::String place = rows_[row].place;
    on_tree(action, place);
}

void Tree::choose(int row) {
    chosen_ = rows_[row].place;
    chosen_pin_ = rows_[row].is_pinned;
    viewport()->update();
}

void Tree::mousePressEvent(QMouseEvent *event) {
    pressed_ = rust::String();
    const int row = row_at(event->pos());
    if (row < 0) {
        return;
    }
    if (event->button() == Qt::MiddleButton) {
        act("new-tab", row);
    } else if (event->button() == Qt::LeftButton) {
        choose(row);
        if (rows_[row].has_arrow && arrow_area(row).contains(event->pos())) {
            act("toggle", row);
        } else {
            // What was clicked is decided now, whatever moves before the
            // button is released.
            pressed_ = rows_[row].place;
        }
    }
}

void Tree::mouseReleaseEvent(QMouseEvent *event) {
    if ((event->button() == Qt::LeftButton) && (!pressed_.empty())) {
        const rust::String place = pressed_;
        pressed_ = rust::String();
        on_tree("go", place);
    }
}

void Tree::mouseDoubleClickEvent(QMouseEvent *event) {
    const int row = row_at(event->pos());
    if ((event->button() != Qt::LeftButton) || (row < 0) || (!rows_[row].has_arrow)) {
        return;
    }
    // The first click went there, and the second looks inside.
    act("toggle", row);
}

void Tree::mouseMoveEvent(QMouseEvent *event) {
    const int row = row_at(event->pos());
    if (row != hovered_) {
        hovered_ = row;
        viewport()->update();
    }
}

void Tree::leaveEvent(QEvent *) {
    hovered_ = -1;
    viewport()->update();
}

void Tree::contextMenuEvent(QContextMenuEvent *event) {
    const bool is_keyboard = event->reason() == QContextMenuEvent::Keyboard;
    const int row = is_keyboard ? chosen_row() : row_at(viewport()->mapFromGlobal(event->globalPos()));
    if (row >= 0) {
        act("menu", row);
    }
}

bool Tree::viewportEvent(QEvent *event) {
    if (event->type() == QEvent::ToolTip) {
        const auto *help = static_cast<QHelpEvent *>(event);
        const int row = row_at(help->pos());
        QString tip;
        if (row >= 0) {
            const int left = MARGIN + (rows_[row].depth * INDENT) + ARROW_SPACE + ICON_SPACE;
            const QString name = to_qt(rows_[row].name);
            if ((left + fontMetrics().horizontalAdvance(name)) > viewport()->width()) {
                tip = name;
            }
        }
        QToolTip::showText(help->globalPos(), tip, viewport());
        return true;
    }
    return QAbstractScrollArea::viewportEvent(event);
}

// ----- The keyboard -----

int Tree::chosen_row() const {
    int current = -1;
    for (std::size_t row = 0; row < rows_.size(); ++row) {
        if ((rows_[row].place == chosen_) && (rows_[row].is_pinned == chosen_pin_)) {
            return static_cast<int>(row);
        }
        if (rows_[row].is_current && (!rows_[row].is_pinned)) {
            current = static_cast<int>(row);
        }
    }
    return current;
}

rust::String Tree::chosen() const {
    const int row = chosen_row();
    return (row < 0) ? rust::String() : rows_[row].place;
}

void Tree::keyPressEvent(QKeyEvent *event) {
    const int row = chosen_row();
    const int last = static_cast<int>(rows_.size()) - 1;
    const bool is_plain = (event->modifiers() & ~Qt::KeypadModifier) == Qt::NoModifier;
    if ((row < 0) || (!is_plain)) {
        QAbstractScrollArea::keyPressEvent(event);
        return;
    }
    int next = row;
    switch (event->key()) {
    case Qt::Key_Up:
        next = qMax(0, row - 1);
        break;
    case Qt::Key_Down:
        next = qMin(last, row + 1);
        break;
    case Qt::Key_Home:
        next = 0;
        break;
    case Qt::Key_End:
        next = last;
        break;
    case Qt::Key_Right:
        if (rows_[row].has_arrow && (!rows_[row].is_open)) {
            act("open", row);
            return;
        }
        next = (rows_[row].is_open) ? qMin(last, row + 1) : row;
        break;
    case Qt::Key_Left:
        if (rows_[row].is_open) {
            act("close", row);
            return;
        }
        // Go to the folder that this one is in.
        while ((next > 0) && (rows_[next].depth >= rows_[row].depth) && (rows_[row].depth > 0)) {
            --next;
        }
        break;
    case Qt::Key_Return:
    case Qt::Key_Enter:
        act("go", row);
        return;
    default:
        QAbstractScrollArea::keyPressEvent(event);
        return;
    }
    choose(next);
    reveal(next);
}

void Tree::focusInEvent(QFocusEvent *) { viewport()->update(); }

void Tree::focusOutEvent(QFocusEvent *) { viewport()->update(); }

} // namespace aptus
