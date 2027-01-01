// Colours, fonts and icons.
#pragma once

#include <QColor>
#include <QIcon>
#include <QPainter>
#include <QString>

#include "rust/cxx.h"

namespace aptus {

/// The colours of one appearance.  They match those on Windows.
struct Colours {
    QColor background, panel, hover, text, faint_text, line, heading, selection, strip, pin;
};

const Colours &colours();

/// An icon from the desktop's theme, or one of Qt's own if it has none of that
/// name.  They are kept, because looking for them is slow.
QIcon icon(const QString &name);

/// The icon of a program, by name or by path.  It is empty if there is none.
QIcon program_icon(const QString &name);

/// Chooses the theme that icons come from, if Qt has not found a useful one.
void choose_icon_theme();

void draw_cross(QPainter &painter, const QRect &area, bool is_hovered);
void draw_pin(QPainter &painter, QPoint centre);

inline QString to_qt(rust::Str text) {
    return QString::fromUtf8(text.data(), static_cast<qsizetype>(text.size()));
}

inline QString to_qt(const rust::String &text) {
    return QString::fromUtf8(text.data(), static_cast<qsizetype>(text.size()));
}

/// Text for a control, by its key in the language file.
QString words(const char *key);

/// Tells the Rust part about sizes that the user has chosen.
void report_layout();

} // namespace aptus
