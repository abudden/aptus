#include "list.h"

#include <QApplication>
#include <QContextMenuEvent>
#include <QDateTime>
#include <QDrag>
#include <QHeaderView>
#include <QHelpEvent>
#include <QLocale>
#include <QMimeData>
#include <QMouseEvent>
#include <QPainter>
#include <QScrollBar>
#include <QStyledItemDelegate>
#include <QToolTip>
#include <algorithm>
#include <limits>

#include "theme.h"

namespace aptus {

namespace {

constexpr int ICON = 16;
/// The space beside the icon and the text, which the style also uses.
constexpr int PADDING = 14;

/// Shortens a name by removing letters before its extension, which always
/// stays visible.
QString shortened(const QString &name, const QFontMetrics &metrics, int width) {
    if (metrics.horizontalAdvance(name) <= width) {
        return name;
    }
    // Very long "extensions" are really part of the name.
    constexpr int LONGEST_EXTENSION = 12;
    const qsizetype dot = name.lastIndexOf('.');
    const bool has_extension = (dot > 0) && ((name.size() - dot) <= LONGEST_EXTENSION);
    const QString extension = has_extension ? name.mid(dot) : QString();
    const int space = width - metrics.horizontalAdvance(extension);
    return metrics.elidedText(name.left(name.size() - extension.size()), Qt::ElideRight, space) +
           extension;
}

/// Draws the rows.
class Painter : public QStyledItemDelegate {
  public:
    using QStyledItemDelegate::QStyledItemDelegate;

    QSize sizeHint(const QStyleOptionViewItem &option, const QModelIndex &index) const override {
        Q_UNUSED(index);
        return QSize(100, qMax(ICON + 2, option.fontMetrics.height() + 3));
    }

    /// Pointing at a name that does not fit shows all of it.
    bool helpEvent(QHelpEvent *event, QAbstractItemView *view, const QStyleOptionViewItem &option,
                   const QModelIndex &index) override {
        const QString text = index.data(Qt::DisplayRole).toString();
        const int icon = (index.column() == NameColumn) ? (ICON + 5) : 0;
        const int needed = view->fontMetrics().horizontalAdvance(text) + icon + 8;
        const bool is_shortened = needed > option.rect.width();
        QToolTip::showText(event->globalPos(), is_shortened ? text : QString(), view->viewport());
        return true;
    }

    void paint(QPainter *painter, const QStyleOptionViewItem &option,
               const QModelIndex &index) const override {
        const Colours &c = colours();
        const QRect area = option.rect;
        if (option.state & QStyle::State_Selected) {
            painter->fillRect(area, c.selection);
        }
        const auto *list = static_cast<const List *>(option.widget);
        const int row = index.row();
        if (row == list->drop_row()) {
            painter->fillRect(area, c.hover);
        }
        painter->setPen(list->is_cut(row) ? c.faint_text : c.text);
        painter->setFont(option.font);
        QRect space = area.adjusted(4, 0, -4, 0);
        const QString text = index.data(Qt::DisplayRole).toString();
        if (index.column() == NameColumn) {
            const QIcon picture = index.data(Qt::DecorationRole).value<QIcon>();
            const int top = area.top() + ((area.height() - ICON) / 2);
            const bool is_faint = index.data(Qt::UserRole).toBool() || list->is_cut(row);
            painter->setOpacity(is_faint ? 0.5 : 1.0);
            picture.paint(painter, space.left(), top, ICON, ICON);
            painter->setOpacity(1.0);
            space.setLeft(space.left() + ICON + 5);
            painter->drawText(space, Qt::AlignVCenter | Qt::AlignLeft,
                              shortened(text, option.fontMetrics, space.width()));
        } else {
            const auto side = (index.column() == SizeColumn) ? Qt::AlignRight : Qt::AlignLeft;
            painter->drawText(space, Qt::AlignVCenter | side,
                              option.fontMetrics.elidedText(text, Qt::ElideRight, space.width()));
        }
        if ((option.state & QStyle::State_HasFocus) && (index.column() == NameColumn)) {
            painter->setPen(QPen(c.faint_text, 1, Qt::DotLine));
            painter->drawRect(area.adjusted(0, 0, -1, -1));
        }
    }
};

} // namespace

// ----- What is shown -----

void Files::replace(rust::Box<ListData> data) {
    beginResetModel();
    data_.emplace(std::move(data));
    endResetModel();
}

int Files::rowCount(const QModelIndex &parent) const {
    return (parent.isValid() || (!data_)) ? 0 : (*data_)->row_count();
}

int Files::columnCount(const QModelIndex &parent) const {
    return parent.isValid() ? 0 : ColumnCount;
}

QString Files::name(int row) const { return data_ ? to_qt((*data_)->name(row)) : QString(); }

int Files::row_of(const QString &name) const {
    for (int row = 0; row < rowCount(); ++row) {
        if (this->name(row) == name) {
            return row;
        }
    }
    return -1;
}

int Files::find(const QString &text, int start) const {
    const QByteArray bytes = text.toUtf8();
    const rust::Str wanted(bytes.constData(), static_cast<std::size_t>(bytes.size()));
    return data_ ? (*data_)->find(wanted, start) : -1;
}

const Files::Type &Files::type_of(int row) const {
    const QString name = this->name(row);
    const qsizetype dot = name.lastIndexOf('.');
    const QString key = (dot > 0) ? name.mid(dot).toLower() : name;
    auto found = types_.find(key);
    if (found == types_.end()) {
        // Only the name is looked at, because reading every file would be slow.
        const QMimeType type = database_.mimeTypeForFile(name, QMimeDatabase::MatchExtension);
        Type known;
        known.name = type.isDefault() ? words("type.file") : type.comment();
        known.icon = QIcon::fromTheme(type.iconName());
        if (known.icon.isNull()) {
            known.icon = QIcon::fromTheme(type.genericIconName());
        }
        if (known.icon.isNull() || type.isDefault()) {
            known.icon = icon("text-x-generic");
        }
        found = types_.insert(key, known);
    }
    return *found;
}

QVariant Files::data(const QModelIndex &index, int role) const {
    if ((!index.isValid()) || (!data_)) {
        return QVariant();
    }
    const int row = index.row();
    if (role == Qt::UserRole) {
        // Whether to draw it faintly.
        return (*data_)->is_hidden(row);
    }
    if ((role == Qt::DecorationRole) && (index.column() == NameColumn)) {
        return is_folder(row) ? icon("folder") : type_of(row).icon;
    }
    if (role != Qt::DisplayRole) {
        return QVariant();
    }
    switch (index.column()) {
    case NameColumn:
        return name(row);
    case ModifiedColumn: {
        const qint64 seconds = (*data_)->modified(row);
        if (seconds == std::numeric_limits<qint64>::min()) {
            return QString();
        }
        const QDateTime time = QDateTime::fromSecsSinceEpoch(seconds);
        return QLocale::system().toString(time.date(), QLocale::ShortFormat) + " " +
               time.time().toString("HH:mm");
    }
    case TypeColumn:
        return is_folder(row) ? words("type.folder") : type_of(row).name;
    case SizeColumn:
        return to_qt((*data_)->size_text(row));
    default:
        return QVariant();
    }
}

QVariant Files::headerData(int section, Qt::Orientation orientation, int role) const {
    if (orientation != Qt::Horizontal) {
        return QVariant();
    }
    if (role == Qt::TextAlignmentRole) {
        return int(Qt::AlignVCenter | ((section == SizeColumn) ? Qt::AlignRight : Qt::AlignLeft));
    }
    if (role == Qt::DisplayRole) {
        constexpr const char *KEYS[] = {"column.name", "column.modified", "column.type",
                                        "column.size"};
        return words(KEYS[section]);
    }
    return QVariant();
}

Qt::ItemFlags Files::flags(const QModelIndex &index) const {
    return index.isValid() ? (Qt::ItemIsEnabled | Qt::ItemIsSelectable | Qt::ItemIsDragEnabled |
                              Qt::ItemNeverHasChildren)
                           : Qt::NoItemFlags;
}

// ----- The list -----

List::List(QWidget *parent) : QTreeView(parent), files_(new Files(this)) {
    setModel(files_);
    setItemDelegate(new Painter(this));
    setFrameShape(QFrame::NoFrame);
    setRootIsDecorated(false);
    setItemsExpandable(false);
    setIndentation(0);
    // This is what makes large folders fast.
    setUniformRowHeights(true);
    setSelectionMode(QAbstractItemView::ExtendedSelection);
    setSelectionBehavior(QAbstractItemView::SelectRows);
    setAllColumnsShowFocus(false);
    setVerticalScrollMode(QAbstractItemView::ScrollPerItem);
    setHorizontalScrollMode(QAbstractItemView::ScrollPerPixel);
    setEditTriggers(QAbstractItemView::NoEditTriggers);
    setExpandsOnDoubleClick(false);
    setDragEnabled(true);
    setAcceptDrops(true);

    QHeaderView *heading = header();
    heading->setStretchLastSection(false);
    heading->setSectionsMovable(false);
    heading->setSectionsClickable(true);
    heading->setSortIndicatorShown(true);
    heading->setHighlightSections(false);
    heading->setMinimumSectionSize(40);
    connect(heading, &QHeaderView::sectionClicked, this, [](int column) { on_sort(column); });
    connect(heading, &QHeaderView::sectionResized, this, [this](int column, int, int) {
        if (!is_changing_) {
            is_name_automatic_ = is_name_automatic_ && (column != NameColumn);
            report_layout();
        }
    });
    connect(heading, &QHeaderView::sectionHandleDoubleClicked, this, [this](int column) {
        if (column == NameColumn) {
            is_name_automatic_ = true;
            fit_name_column();
            report_layout();
        }
    });
}

void List::set_columns(rust::Slice<const std::int32_t> columns) {
    is_changing_ = true;
    is_name_automatic_ = columns[NameColumn] <= 0;
    for (int column = 0; column < ColumnCount; ++column) {
        if (columns[column] > 0) {
            setColumnWidth(column, columns[column]);
        }
    }
    is_changing_ = false;
    fit_name_column();
}

std::array<std::int32_t, ColumnCount> List::columns() const {
    return {is_name_automatic_ ? 0 : columnWidth(NameColumn), columnWidth(ModifiedColumn),
            columnWidth(TypeColumn), columnWidth(SizeColumn)};
}

int List::width_of_name(int row) const {
    return fontMetrics().horizontalAdvance(files_->name(row)) + ICON + PADDING;
}

void List::fit_name_column() {
    if (!is_name_automatic_) {
        return;
    }
    // Measuring every name would be slow in a large folder.  The widest is
    // nearly always among those with the most letters.
    constexpr std::size_t MEASURED = 40;
    std::vector<std::pair<qsizetype, int>> lengths;
    for (int row = 0; row < files_->rowCount(); ++row) {
        lengths.emplace_back(-files_->name(row).size(), row);
    }
    const std::size_t count = std::min(MEASURED, lengths.size());
    std::partial_sort(lengths.begin(), lengths.begin() + static_cast<std::ptrdiff_t>(count),
                      lengths.end());
    int widest = 200;
    for (std::size_t index = 0; index < count; ++index) {
        widest = qMax(widest, width_of_name(lengths[index].second));
    }
    // Keep the other columns in view if there is room for them at all.
    const int others =
        columnWidth(ModifiedColumn) + columnWidth(TypeColumn) + columnWidth(SizeColumn);
    const int room = qMax(200, viewport()->width() - others);
    is_changing_ = true;
    setColumnWidth(NameColumn, qMin(widest, room));
    is_changing_ = false;
}

void List::resizeEvent(QResizeEvent *event) {
    QTreeView::resizeEvent(event);
    fit_name_column();
}

void List::changeEvent(QEvent *event) {
    QTreeView::changeEvent(event);
    if (event->type() == QEvent::FontChange) {
        fit_name_column();
    }
}

void List::show_files(rust::Box<ListData> data, const ListState &state, int sort_column,
                      bool descending) {
    is_changing_ = true;
    files_->replace(std::move(data));
    header()->setSortIndicator(sort_column, descending ? Qt::DescendingOrder : Qt::AscendingOrder);
    fit_name_column();
    is_changing_ = true;
    select({state.selected.data(), state.selected.size()});
    if (state.focused >= 0) {
        const QModelIndex index = files_->index(state.focused, 0);
        selectionModel()->setCurrentIndex(index, QItemSelectionModel::NoUpdate);
    }
    // The scroll bar does not know the number of rows until they have been
    // laid out.
    doItemsLayout();
    verticalScrollBar()->setValue(state.top);
    if ((state.focused >= 0) && (!state.selected.empty())) {
        scrollTo(files_->index(state.focused, 0));
    }
    is_changing_ = false;
    place_editor();
}

ListState List::state() const {
    ListState state;
    // Ask for ranges, because there can be many thousands of rows.
    for (const QItemSelectionRange &range : selectionModel()->selection()) {
        for (int row = range.top(); row <= range.bottom(); ++row) {
            state.selected.push_back(row);
        }
    }
    std::sort(state.selected.begin(), state.selected.end());
    state.focused = currentIndex().isValid() ? currentIndex().row() : -1;
    state.top = verticalScrollBar()->value();
    return state;
}

void List::select(rust::Slice<const std::int32_t> rows) {
    QItemSelection selection;
    // Join neighbouring rows, as selecting them one at a time is slow.
    for (std::size_t start = 0; start < rows.size();) {
        std::size_t end = start;
        while (((end + 1) < rows.size()) && (rows[end + 1] == (rows[end] + 1))) {
            ++end;
        }
        selection.select(files_->index(rows[start], 0),
                         files_->index(rows[end], ColumnCount - 1));
        start = end + 1;
    }
    selectionModel()->select(selection, QItemSelectionModel::ClearAndSelect);
}

void List::go_to(int row) {
    const QModelIndex index = files_->index(row, 0);
    selectionModel()->setCurrentIndex(index, QItemSelectionModel::NoUpdate);
    scrollTo(index);
}

void List::selectionChanged(const QItemSelection &selected, const QItemSelection &deselected) {
    QTreeView::selectionChanged(selected, deselected);
    if (!is_changing_) {
        on_list("selected", -1);
    }
}

void List::mousePressEvent(QMouseEvent *event) {
    const QModelIndex index = indexAt(event->pos());
    if (event->button() == Qt::MiddleButton) {
        if (index.isValid() && files_->is_folder(index.row())) {
            on_list("new-tab", index.row());
        }
        return;
    }
    if (event->button() == Qt::RightButton) {
        // The menu decides what this selects.
        setFocus();
        return;
    }
    QTreeView::mousePressEvent(event);
}

void List::mouseDoubleClickEvent(QMouseEvent *event) {
    const QModelIndex index = indexAt(event->pos());
    if ((event->button() == Qt::LeftButton) && index.isValid()) {
        on_list("open", index.row());
    }
}

void List::contextMenuEvent(QContextMenuEvent *event) {
    if (event->reason() == QContextMenuEvent::Keyboard) {
        on_list(selectionModel()->hasSelection() ? "menu" : "background-menu", -1);
        return;
    }
    const QPoint position = viewport()->mapFromGlobal(event->globalPos());
    const QModelIndex index = indexAt(position);
    bool is_on_file = index.isValid();
    if (is_on_file && (!selectionModel()->isSelected(index))) {
        // To the right of a name is the folder, because one that fills its
        // list would otherwise have nowhere to click.
        const int left = position.x() + horizontalScrollBar()->value();
        is_on_file = left < width_of_name(index.row());
        if (is_on_file) {
            selectionModel()->setCurrentIndex(index, QItemSelectionModel::ClearAndSelect |
                                                         QItemSelectionModel::Rows);
        }
    }
    if (is_on_file) {
        on_list("menu", index.row());
    } else {
        clearSelection();
        on_list("background-menu", -1);
    }
}

// ----- Dragging -----

void List::startDrag(Qt::DropActions) {
    const rust::String uris = dragged_files();
    if (uris.empty()) {
        return;
    }
    auto *data = new QMimeData();
    data->setData("text/uri-list", QByteArray(uris.data(), static_cast<qsizetype>(uris.size())));
    auto *drag = new QDrag(this);
    drag->setMimeData(data);
    const QModelIndex index = currentIndex().siblingAtColumn(0);
    drag->setPixmap(index.data(Qt::DecorationRole).value<QIcon>().pixmap(32, 32));
    // Whoever receives the files does the work, even to move them.
    drag->exec(Qt::CopyAction | Qt::MoveAction | Qt::LinkAction, Qt::MoveAction);
}

DropPlace List::drop_place(QPoint position) const {
    DropPlace place;
    const QModelIndex index = indexAt(position);
    if (index.isValid() && files_->is_folder(index.row())) {
        place.row = index.row();
    }
    return place;
}

void List::set_drop_row(int row) {
    if (row != drop_row_) {
        drop_row_ = row;
        viewport()->update();
    }
}

void List::dragEnterEvent(QDragEnterEvent *event) { files_entered(event); }

void List::dragMoveEvent(QDragMoveEvent *event) {
    const QPoint position = event->position().toPoint();
    DropPlace place = drop_place(position);
    const bool can_drop = files_moved(event, place);
    set_drop_row(can_drop ? place.row : -1);
    // Near the top or bottom, scroll.
    const int height = viewport()->height();
    const int step = (position.y() < 20) ? -1 : ((position.y() > (height - 20)) ? 1 : 0);
    if (step != 0) {
        verticalScrollBar()->setValue(verticalScrollBar()->value() + step);
    }
}

void List::dragLeaveEvent(QDragLeaveEvent *) { set_drop_row(-1); }

void List::dropEvent(QDropEvent *event) {
    set_drop_row(-1);
    setState(QAbstractItemView::NoState);
    files_dropped(event, drop_place(event->position().toPoint()));
}

void List::show_cut(rust::Slice<const std::int32_t> rows) {
    const QSet<int> cut(rows.begin(), rows.end());
    if (cut != cut_) {
        cut_ = cut;
        viewport()->update();
    }
}

// ----- Typing a new name -----

void List::edit(const QString &name, int selected) {
    delete editor_;
    edited_ = name;
    const int row = files_->row_of(name);
    if (row < 0) {
        return;
    }
    scrollTo(files_->index(row, 0));
    editor_ = new NameBox(name, selected, viewport());
    place_editor();
}

/// Keeps the box over its file, wherever that moves to.
void List::place_editor() {
    if ((!editor_) || editor_->has_left()) {
        return;
    }
    const int row = files_->row_of(edited_);
    if (row < 0) {
        // The file has gone.
        delete editor_;
        return;
    }
    QRect area = visualRect(files_->index(row, 0));
    area.setLeft(area.left() + ICON + 5);
    area.setWidth(qMax(area.width(), width_of_name(row) + 40));
    const int height = editor_->sizeHint().height();
    area.setTop(area.center().y() - (height / 2));
    area.setHeight(height);
    editor_->setGeometry(area);
    if (editor_->isHidden()) {
        editor_->show();
        editor_->setFocus();
    }
}

void List::scrollContentsBy(int x, int y) {
    QTreeView::scrollContentsBy(x, y);
    place_editor();
}

void List::keyboardSearch(const QString &text) {
    // Letters typed quickly make up the start of a name.
    constexpr qint64 PAUSE = 1000;
    const bool is_new = (!searched_.isValid()) || (searched_.elapsed() > PAUSE);
    searched_.start();
    // The same letter again goes to the next name that starts with it.
    const bool is_repeated = (!is_new) && (search_ == text);
    search_ = (is_new || is_repeated) ? text : (search_ + text);
    const int current = currentIndex().isValid() ? currentIndex().row() : -1;
    const int start = (is_new || is_repeated) ? (current + 1) : qMax(0, current);
    const int row = files_->find(search_, start);
    if (row >= 0) {
        setCurrentIndex(files_->index(row, 0));
    }
}

} // namespace aptus
