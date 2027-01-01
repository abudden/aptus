# Tools for building and testing Aptus Explorer for Windows and Linux.

# The base image can be overridden, for example to use a local mirror.  It needs
# Debian 13 or later: older versions of Wine cannot run current Rust programs.
ARG RUST_IMAGE=rust:1-trixie
# A program for Linux works only with the version of each library that it was
# built with, or a later one, so this is deliberately an older Debian (12).
ARG LINUX_RUST_IMAGE=rust:1-bookworm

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

# --- The Linux version: Rust plus Qt.  The icons are only for its tests. ---
FROM ${LINUX_RUST_IMAGE} AS linux
RUN apt-get update \
    && apt-get install --yes --no-install-recommends \
        g++ pkg-config git qt6-base-dev adwaita-icon-theme shared-mime-info \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /work
