// What the app host does only on Windows, where no desktop session starts the
// daemon, supplies an icon theme or gives a program a private runtime folder.
#pragma once
#include <QIcon>
#include <QQuickImageProvider>
#include <QString>

namespace winhost {
/// Find the client beside this program and have it start the daemon if needed.
/// Blocks until the daemon answers or the client gives up.
void startSession();
/// Quit when `happy-bot quit` asks for it, which Setup does before it replaces the
/// programs. Also gives the app the identity of its Start menu entry, so that
/// both share one button on the taskbar.
void joinDesktop();
/// The lock that keeps a second app from starting, in Happy Bot's private folder.
QString lockFile();
/// Use the packaged Breeze icons.
void useIcons(const QString &contents);
/// An icon of one color in black or white, whichever the taskbar shows clearly.
QIcon onTaskbar(const QIcon &icon);

/// Draws what Windows shows for an application, asked as `image://shell/ADDRESS`
/// with the address the daemon's catalog gives (`shell:AppsFolder\ID`). Any other
/// address gets no picture, so no file is ever read for its icon. Qt asks from a
/// thread of its own, because Windows may have to look the picture up.
class ShellIcons final : public QQuickImageProvider {
public:
    ShellIcons() : QQuickImageProvider(Image, ForceAsynchronousImageLoading) {}
    QImage requestImage(const QString &escaped, QSize *size, const QSize &wanted) override;
};
}
