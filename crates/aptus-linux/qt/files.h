// Exchanging files with other programs, by dragging and with the clipboard.
#pragma once

#include <QDropEvent>
#include <QLineEdit>
#include <QPointer>
#include <functional>

#include "aptus-linux/src/bridge.rs.h"

namespace aptus {

/// Somewhere that files can be dropped: a place in the tree, or else a tab, or
/// else a row of the list.
struct DropPlace {
    rust::String place;
    int tab = -1;
    int row = -1;
};

/// Call these from the events of the same names.
bool files_entered(QDragEnterEvent *event);
bool files_moved(QDragMoveEvent *event, const DropPlace &place);
void files_dropped(QDropEvent *event, const DropPlace &place);

/// A box over a name, for typing another.
class NameBox : public QLineEdit {
  public:
    /// `selected` is how many letters to select.
    NameBox(const QString &name, int selected, QWidget *parent);

    bool has_left() const { return has_left_; }

  protected:
    void keyPressEvent(QKeyEvent *event) override;
    void focusOutEvent(QFocusEvent *event) override;

  private:
    /// Takes the box away.  It is deleted later, as it can be in the middle of
    /// an event.
    void leave();
    bool has_left_ = false;

    friend void end_editing();
};

inline rust::String to_rust(const QString &text) {
    const QByteArray bytes = text.toUtf8();
    return rust::String(bytes.constData(), static_cast<std::size_t>(bytes.size()));
}

} // namespace aptus
