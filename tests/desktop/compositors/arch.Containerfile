# Arch image for tests/desktop/compositors.sh: Hyprland, nested in a virtual KWin.
FROM docker.io/library/archlinux:latest
RUN pacman -Syu --noconfirm --needed rust cmake gcc clang perl make git jq which procps-ng findutils python python-gobject dbus \
    qt6-base qt6-declarative qt6-wayland qt6-svg sway wtype grim hyprland plocate xdg-utils diffutils mesa kwin && pacman -Scc --noconfirm
RUN useradd -u 1000 -m tester
