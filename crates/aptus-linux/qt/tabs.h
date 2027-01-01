// The row, or rows, of tabs.
#pragma once

#include <QBasicTimer>
#include <QLineEdit>
#include <QPointer>
#include <QWidget>
#include <vector>

#include "aptus-linux/src/bridge.rs.h"

namespace aptus {

class Tabs : public QWidget {
  public:
    explicit Tabs(QWidget *parent);

    void set_tabs(rust::Slice<const TabLook> tabs, int active);
    void edit(int index, const QString &text);

    /// Tabs use as many rows as they need, so the height depends on the width.
    bool hasHeightForWidth() const override { return true; }
    int heightForWidth(int width) const override;
    QSize sizeHint() const override;
    QSize minimumSizeHint() const override { return QSize(100, row_height()); }

  protected:
    void paintEvent(QPaintEvent *event) override;
    void mousePressEvent(QMouseEvent *event) override;
    void mouseMoveEvent(QMouseEvent *event) override;
    void mouseReleaseEvent(QMouseEvent *event) override;
    void mouseDoubleClickEvent(QMouseEvent *event) override;
    void contextMenuEvent(QContextMenuEvent *event) override;
    void leaveEvent(QEvent *event) override;
    void dragEnterEvent(QDragEnterEvent *event) override;
    void dragMoveEvent(QDragMoveEvent *event) override;
    void dragLeaveEvent(QDragLeaveEvent *event) override;
    void dropEvent(QDropEvent *event) override;
    void timerEvent(QTimerEvent *event) override;
    void resizeEvent(QResizeEvent *event) override;
    bool event(QEvent *event) override;
    bool eventFilter(QObject *object, QEvent *event) override;

  private:
    /// Where everything goes in a given width.
    struct Layout {
        std::vector<QRect> tabs;
        QRect new_tab;
        int rows = 1;
        /// The first row that there is room for.
        int first_row = 0;
    };

    Layout arrange(int width, int most_rows) const;
    int most_rows() const;
    int row_height() const;
    int width_of(const TabLook &tab) const;
    std::vector<std::int32_t> widths() const;
    int tab_at(QPoint position) const;
    QRect close_area(int index) const;
    bool can_close(int index) const;
    void finish_editing(bool accept);

    std::vector<TabLook> tabs_;
    int active_ = 0;
    Layout layout_;
    QPoint pointer_ = QPoint(-1, -1);
    /// The tab being dragged, or -1.
    int dragged_ = -1;
    QPoint pressed_at_;
    bool is_dragging_ = false;
    bool pressed_close_ = false;
    QPointer<QLineEdit> editor_;
    /// Goes to a tab that files are held over.
    QBasicTimer hold_;
    int held_ = -1;
};

} // namespace aptus
