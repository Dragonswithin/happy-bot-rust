// What the app host does only on Windows, where no desktop session starts the
// daemon, supplies an icon theme or gives a program a private runtime folder.
#pragma once
#include <QIcon>
#include <QString>

namespace winhost {
/// Find the client beside this program and have it start the daemon if needed.
/// Blocks until the daemon answers or the client gives up.
void startSession();
/// The lock that keeps a second app from starting, in Happy Bot's private folder.
QString lockFile();
/// Use the packaged Breeze icons.
void useIcons(const QString &contents);
/// An icon of one color in black or white, whichever the taskbar shows clearly.
QIcon onTaskbar(const QIcon &icon);
}
