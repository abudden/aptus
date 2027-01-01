# Tools for building Aptus Explorer for Windows and testing it on Linux.

# The base image can be overridden, for example to use a local mirror.  It needs
# Debian 13 or later: older versions of Wine cannot run current Rust programs.
ARG RUST_IMAGE=rust:1-trixie

# --- Compiler: Rust plus the MinGW linker and resource compiler, and Git for the
# version number. ---
FROM ${RUST_IMAGE} AS build
RUN apt-get update \
    && apt-get install --yes --no-install-recommends gcc-mingw-w64-x86-64 git \
    && rm -rf /var/lib/apt/lists/*
RUN rustup target add x86_64-pc-windows-gnu
WORKDIR /work

# --- UI tests: the above plus Wine and a virtual screen. ---
FROM build AS ui-test
RUN apt-get update \
    && apt-get install --yes --no-install-recommends wine64 wine xvfb xauth \
    && rm -rf /var/lib/apt/lists/*
