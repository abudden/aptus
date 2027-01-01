// The files in a folder, as rows of details.
#pragma once

#include <QAbstractTableModel>
#include <QElapsedTimer>
#include <QHash>
#include <QMimeDatabase>
#include <QSet>
#include <QTreeView>
#include <array>
#include <optional>

#include "aptus-linux/src/bridge.rs.h"
#include "files.h"

namespace aptus {

enum Column { NameColumn, ModifiedColumn, TypeColumn, SizeColumn, ColumnCount };

/// Gives the list what it shows.  The Rust part has already sorted it.
class Files : public QAbstractTableModel {
  public:
    explicit Files(QObject *parent) : QAbstractTableModel(parent) {}

    void replace(rust::Box<ListData> data);
    QString name(int row) const;
    bool is_folder(int row) const { return data_ && (*data_)->is_folder(row); }
    /// The row with exactly this name, or -1.
    int row_of(const QString &name) const;
    int find(const QString &text, int start) const;

    int rowCount(const QModelIndex &parent = QModelIndex()) const override;
    int columnCount(const QModelIndex &parent = QModelIndex()) const override;
    QVariant data(const QModelIndex &index, int role) const override;
    QVariant headerData(int section, Qt::Orientation orientation, int role) const override;
    Qt::ItemFlags flags(const QModelIndex &index) const override;

  private:
    /// What is known about a type of file.
    struct Type {
        QString name;
        QIcon icon;
    };
    const Type &type_of(int row) const;

    std::optional<rust::Box<ListData>> data_;
    /// By extension, or by the whole name for files without one.
    mutable QHash<QString, Type> types_;
    QMimeDatabase database_;
};

class List : public QTreeView {
  public:
    explicit List(QWidget *parent);

    void show_files(rust::Box<ListData> data, const ListState &state, int sort_column,
                    bool descending);
    ListState state() const;
    void select(rust::Slice<const std::int32_t> rows);
    /// Gives a row the keyboard without selecting it, and shows it.
    void go_to(int row);
    void set_columns(rust::Slice<const std::int32_t> columns);
    /// The widths, where zero for the name means as wide as necessary.
    std::array<std::int32_t, ColumnCount> columns() const;
    void fit_name_column();
    void show_cut(rust::Slice<const std::int32_t> rows);
    /// Shows a box for a new name over the one that a file has.
    void edit(const QString &name, int selected);
    bool is_cut(int row) const { return cut_.contains(row); }
    /// The folder that files would be dropped in, or -1.
    int drop_row() const { return drop_row_; }
    /// The space for a name after its icon.
    int width_of_name(int row) const;

    void keyboardSearch(const QString &text) override;

  protected:
    void mousePressEvent(QMouseEvent *event) override;
    void mouseDoubleClickEvent(QMouseEvent *event) override;
    void contextMenuEvent(QContextMenuEvent *event) override;
    void resizeEvent(QResizeEvent *event) override;
    void changeEvent(QEvent *event) override;
    void selectionChanged(const QItemSelection &selected,
                          const QItemSelection &deselected) override;
    void startDrag(Qt::DropActions actions) override;
    void dragEnterEvent(QDragEnterEvent *event) override;
    void dragMoveEvent(QDragMoveEvent *event) override;
    void dragLeaveEvent(QDragLeaveEvent *event) override;
    void dropEvent(QDropEvent *event) override;
    void scrollContentsBy(int x, int y) override;
    void drawBranches(QPainter *, const QRect &, const QModelIndex &) const override {}

  private:
    Files *files_;
    DropPlace drop_place(QPoint position) const;
    void set_drop_row(int row);
    void place_editor();

    QSet<int> cut_;
    int drop_row_ = -1;
    QPointer<NameBox> editor_;
    /// The name that the file being renamed has now.
    QString edited_;
    bool is_name_automatic_ = true;
    /// Whether the program is changing something, rather than the user.
    bool is_changing_ = false;
    QString search_;
    QElapsedTimer searched_;
};

} // namespace aptus
