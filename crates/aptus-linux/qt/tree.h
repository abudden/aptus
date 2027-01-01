// The directory tree.
//
// Qt's own tree keeps its own record of what is open.  This one only draws the
// rows that it is given, so clicking can never open the wrong folder.
#pragma once

#include <QAbstractScrollArea>
#include <vector>

#include "aptus-linux/src/bridge.rs.h"

namespace aptus {

class Tree : public QAbstractScrollArea {
  public:
    explicit Tree(QWidget *parent);

    void set_rows(rust::Slice<const TreeLook> rows, bool pins_stay, bool reveal);
    /// The folder that the keyboard is on, or nothing.
    rust::String chosen() const;

  protected:
    void paintEvent(QPaintEvent *event) override;
    void resizeEvent(QResizeEvent *event) override;
    void mousePressEvent(QMouseEvent *event) override;
    void mouseMoveEvent(QMouseEvent *event) override;
    void mouseReleaseEvent(QMouseEvent *event) override;
    void mouseDoubleClickEvent(QMouseEvent *event) override;
    void contextMenuEvent(QContextMenuEvent *event) override;
    void keyPressEvent(QKeyEvent *event) override;
    void focusInEvent(QFocusEvent *event) override;
    void focusOutEvent(QFocusEvent *event) override;
    void leaveEvent(QEvent *event) override;
    bool viewportEvent(QEvent *event) override;

  private:
    int row_height() const;
    /// The number of pinned rows that stay at the top.
    int fixed_rows() const;
    int fixed_height() const;
    void update_scroll_bar();
    void reveal(int row);
    QRect area_of(int row) const;
    int row_at(QPoint position) const;
    QRect arrow_area(int row) const;
    int chosen_row() const;
    void choose(int row);
    void act(const char *action, int row);

    std::vector<TreeLook> rows_;
    bool pins_stay_ = true;
    int hovered_ = -1;
    /// What the keyboard is on.  A folder can be in two places, so whether it
    /// is a pin matters too.
    rust::String chosen_;
    bool chosen_pin_ = false;
    /// The folder under the pointer when the button went down.
    rust::String pressed_;
};

} // namespace aptus
