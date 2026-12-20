# shellcheck shell=bash
# Shared by the reference and rewrite smoke tests. Some distros put the Qt 5
# runner first on PATH, so prefer explicitly versioned Qt 6 locations.
find_qt_runner() {
    local runner
    for runner in "${QMLTESTRUNNER:-}" qmltestrunner6 qmltestrunner-qt6 \
            /usr/{lib,lib64,libexec}/qt6/bin/qmltestrunner /usr/lib/qt6/libexec/qmltestrunner; do
        if [[ -n "$runner" ]] && command -v "$runner" >/dev/null; then
            command -v "$runner"
            return
        fi
    done
    echo 'Set QMLTESTRUNNER to the Qt 6 qmltestrunner path.' >&2
    return 1
}
