# shellcheck shell=bash
# Shared by the isolated visual and HTTP comparison suites.
stage_comparison_profile() {
    local source=$1 target=$2 timestamp=$3
    mkdir -p "$target"/{home,config/happy-bot,data/happy-bot,run,cache,state}
    cp "$source" "$target/config/happy-bot/config.json"
    if [[ -d "${source%.json}.data" ]]; then
        cp -R "${source%.json}.data/." "$target/data/happy-bot/"
        find "$target/data/happy-bot" -type f -name '*.json' -exec sed -i "s/@NOW@/$timestamp/g" {} +
    fi
    chmod -R go-rwx "$target"
}

# Run in the same network namespace as the daemon. The caller stops $dav
# with the other fixture processes.
start_comparison_calendar() {
    local root=$1 port_file=$2 i port
    shift 2
    if grep -q @DAV@ "$@"; then
        setsid python3 -IB "$root/tests/visual/dav_fixture.py" "$port_file" & dav=$!
        for ((i=0; i<100; ++i)); do
            [[ -s $port_file ]] && break
            kill -0 "$dav" 2>/dev/null || break
            sleep .05
        done
        if [[ ! -s $port_file ]] || ! kill -0 "$dav" 2>/dev/null; then
            echo "The test calendar did not start." >&2
        elif port=$(<"$port_file") && [[ $port =~ ^[0-9]+$ ]] &&
                sed -i "s|@DAV@|http://127.0.0.1:$port|g" "$@"; then
            return 0
        fi
        # Callers take over cleanup only once the profiles are ready.
        kill "$dav" 2>/dev/null || true
        wait "$dav" 2>/dev/null || true
        unset dav
        return 1
    fi
}
