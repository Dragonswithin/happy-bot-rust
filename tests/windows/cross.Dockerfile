# Rust with the MinGW compiler, to build Windows programs on Linux.
#
# tests/windows/cross.sh builds this once and reuses it. The toolchain matches
# .gitlab-ci.yml's windows-compile job. AWS-LC compiles C for the target.
FROM rust:1.99-trixie
RUN rustup target add x86_64-pc-windows-gnu && rustup component add clippy \
    && apt-get update \
    && apt-get install -y --no-install-recommends gcc-mingw-w64-x86-64 g++-mingw-w64-x86-64 \
    && rm -rf /var/lib/apt/lists/*
# mxc-sdk names a library of Microsoft's own tools. MinGW has the same functions
# in advapi32.
RUN cp /usr/x86_64-w64-mingw32/lib/libadvapi32.a /usr/x86_64-w64-mingw32/lib/libOneCore_apiset.a
