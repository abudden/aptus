#include "theme.h"

#include <QApplication>
#include <QDir>
#include <QFile>
#include <QFontDatabase>
#include <QHash>
#include <QPainterPath>
#include <QPalette>
#include <QProcess>
#include <QStyle>

#include "aptus-linux/src/bridge.rs.h"

namespace aptus {

namespace {

const Colours LIGHT = {
    QColor(255, 255, 255), QColor(243, 243, 243), QColor(225, 235, 245), QColor(20, 20, 20),
    QColor(95, 95, 95),    QColor(215, 215, 215), QColor(0, 84, 153),    QColor(204, 228, 247),
    QColor(226, 226, 226), QColor(205, 50, 50),
};

const Colours DARK = {
    QColor(28, 28, 28),    QColor(42, 42, 42), QColor(62, 66, 72),    QColor(236, 236, 236),
    QColor(165, 165, 165), QColor(70, 70, 70), QColor(125, 190, 250), QColor(20, 78, 122),
    QColor(16, 16, 16),    QColor(240, 100, 100),
};

bool is_dark_now = false;

/// Whether the theme in use has the icons that matter most.
bool has_icons() {
    return QIcon::hasThemeIcon("folder") && QIcon::hasThemeIcon("text-x-generic");
}

/// Runs a small program that reports a setting of the desktop.
QString ask(const QString &program, const QStringList &arguments) {
    QProcess process;
    process.start(program, arguments);
    if ((!process.waitForFinished(500)) || (process.exitCode() != 0)) {
        return QString();
    }
    return QString::fromUtf8(process.readAllStandardOutput()).trimmed().remove('\'');
}

} // namespace

const Colours &colours() { return is_dark_now ? DARK : LIGHT; }

QString words(const char *key) { return to_qt(text(key)); }

void choose_icon_theme() {
    // Qt asks the desktop itself if the right package is installed.
    if (has_icons()) {
        return;
    }
    QStringList names;
    const QString desktop = qEnvironmentVariable("XDG_CURRENT_DESKTOP").toLower();
    if (desktop.contains("xfce")) {
        names << ask("xfconf-query", {"-c", "xsettings", "-p", "/Net/IconThemeName"});
    } else if (desktop.contains("cinnamon")) {
        names << ask("gsettings", {"get", "org.cinnamon.desktop.interface", "icon-theme"});
    } else if (desktop.contains("mate")) {
        names << ask("gsettings", {"get", "org.mate.interface", "icon-theme"});
    } else if (!desktop.isEmpty()) {
        names << ask("gsettings", {"get", "org.gnome.desktop.interface", "icon-theme"});
    }
    names << "Yaru" << "Mint-Y" << "elementary-xfce" << "mate" << "Papirus" << "breeze"
          << "Adwaita" << "gnome";
    for (const QString &name : names) {
        if (!name.isEmpty()) {
            QIcon::setThemeName(name);
            if (has_icons()) {
                return;
            }
        }
    }
}

QIcon icon(const QString &name) {
    static QHash<QString, QIcon> known;
    const auto found = known.constFind(name);
    if (found != known.constEnd()) {
        return *found;
    }
    QIcon result = QIcon::fromTheme(name);
    if (result.isNull()) {
        // Themes lack some of the more particular ones.
        const bool is_folder = name.startsWith("folder") || name.startsWith("user-");
        const bool is_drive = name.startsWith("drive");
        const char *general = is_folder ? "folder" : (is_drive ? "drive-harddisk" : "text-x-generic");
        result = QIcon::fromTheme(general);
        if (result.isNull()) {
            const auto picture = is_folder  ? QStyle::SP_DirIcon
                                 : is_drive ? QStyle::SP_DriveHDIcon
                                            : QStyle::SP_FileIcon;
            result = QApplication::style()->standardIcon(picture);
        }
    }
    known.insert(name, result);
    return result;
}

QIcon program_icon(const QString &name) {
    return name.startsWith('/') ? QIcon(name) : QIcon::fromTheme(name);
}

void apply_theme(bool is_dark, bool is_condensed) {
    is_dark_now = is_dark;
    const Colours &c = colours();
    QPalette palette;
    palette.setColor(QPalette::Window, c.panel);
    palette.setColor(QPalette::WindowText, c.text);
    palette.setColor(QPalette::Base, c.background);
    palette.setColor(QPalette::AlternateBase, c.panel);
    palette.setColor(QPalette::Text, c.text);
    palette.setColor(QPalette::PlaceholderText, c.faint_text);
    palette.setColor(QPalette::Button, c.panel);
    palette.setColor(QPalette::ButtonText, c.text);
    palette.setColor(QPalette::ToolTipBase, c.background);
    palette.setColor(QPalette::ToolTipText, c.text);
    palette.setColor(QPalette::Highlight, c.selection);
    palette.setColor(QPalette::HighlightedText, c.text);
    palette.setColor(QPalette::Link, c.heading);
    for (const auto role : {QPalette::WindowText, QPalette::Text, QPalette::ButtonText}) {
        palette.setColor(QPalette::Disabled, role, c.faint_text);
    }
    QApplication::setPalette(palette);

    // The same size as on Windows, slightly larger than usual because this
    // typeface looks a little small.
    QFont font(is_condensed ? "Aptus Condensed" : "Atkinson Hyperlegible");
    font.setPointSizeF(9.5);
    QApplication::setFont(font);

    const QString style = QString(R"(
        QMenuBar { background: %1; }
        QMenuBar::item { padding: 4px 8px; background: transparent; }
        QMenuBar::item:selected { background: %3; }
        QMenu { background: %1; border: 1px solid %4; padding: 3px; }
        QMenu::item { padding: 4px 28px 4px 28px; color: %5; }
        QMenu::item:selected { background: %3; }
        QMenu::item:disabled { color: %6; }
        QMenu::separator { height: 1px; background: %4; margin: 4px 6px; }
        QMenu::icon { padding-left: 6px; }
        QToolButton { border: none; padding: 4px; }
        QToolButton:hover:enabled { background: %3; }
        QLineEdit { background: %2; border: 1px solid %4; padding: 2px 6px; color: %5; }
        QLineEdit:focus { border: 1px solid %7; }
        QHeaderView { background: %2; }
        QHeaderView::section { background: %2; color: %6; border: none;
            border-right: 1px solid %4; border-bottom: 1px solid %4; padding: 3px 6px; }
        QHeaderView::section:hover { background: %3; }
        QToolTip { background: %2; color: %5; border: 1px solid %4; }
    )")
                              .arg(c.panel.name(), c.background.name(), c.hover.name(),
                                   c.line.name(), c.text.name(), c.faint_text.name(),
                                   c.heading.name());
    qApp->setStyleSheet(style);
}

void draw_cross(QPainter &painter, const QRect &area, bool is_hovered) {
    painter.save();
    painter.setRenderHint(QPainter::Antialiasing);
    painter.setPen(QPen(is_hovered ? colours().pin : colours().faint_text, 1.3));
    const QPointF middle = QRectF(area).center();
    const qreal size = 3.5;
    painter.drawLine(middle + QPointF(-size, -size), middle + QPointF(size, size));
    painter.drawLine(middle + QPointF(-size, size), middle + QPointF(size, -size));
    painter.restore();
}

void draw_pin(QPainter &painter, QPoint centre) {
    const QColor colour = colours().pin;
    painter.fillRect(QRect(centre.x() - 2, centre.y() - 5, 4, 6), colour);
    painter.fillRect(QRect(centre.x() - 4, centre.y() + 1, 8, 1), colour);
    painter.fillRect(QRect(centre.x() - 1, centre.y() + 2, 1, 5), colour);
}

} // namespace aptus
