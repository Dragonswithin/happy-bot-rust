# Fedora 44 image for tests/desktop/compositors.sh: GNOME (mutter), COSMIC (cosmic-comp) and Sway.
FROM registry.fedoraproject.org/fedora:44
RUN dnf -y -q install rust cargo cmake gcc gcc-c++ clang perl make git jq which procps-ng findutils python3 dbus-daemon dbus-tools \
    qt6-qtbase-devel qt6-qtdeclarative-devel qt6-qtwayland qt6-qtsvg qt6-qtbase-private-devel \
    sway wtype grim mutter cosmic-comp plocate xdg-utils python3-gobject && dnf clean all
RUN useradd -u 1000 -m tester
