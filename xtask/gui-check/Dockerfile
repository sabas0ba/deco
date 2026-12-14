# The image `cargo xtask gui-check` runs the GPU frontend in.
#
# It holds only what the frontend needs at run time: a virtual X display
# (Xvfb), Mesa's software Vulkan and OpenGL drivers (lavapipe and llvmpipe),
# the X client libraries winit loads, one monospace font, and xdotool for the
# input the scenario sends. Nothing from the repository is built or copied in:
# the `deco` binary, the `xtask` binary that drives it, the scenario and its
# workspace are mounted read-only when the container starts. The binaries are
# built in a Rust image on this same Debian release (`BUILDER` in
# xtask/src/gui_check.rs), so they need no newer glibc than this image has.
#
# Reproducibility: the base image is pinned by digest, and apt installs from
# a fixed snapshot of the Debian archive (snapshot.sources), so the same file
# always yields the same packages. The version of each package installed by
# name is also written out, so that moving the snapshot shows which ones
# changed.
#
# Xvfb in Debian 13 has open advisories (see docs/testing.md). They concern
# requests from hostile X clients. The only clients here are the editor under
# test and xdotool, and the container runs with no network, no capabilities and
# a read-only root filesystem (xtask/src/gui_check.rs).

# The registry is an argument so that a mirror of Docker Hub can be used where
# Docker Hub refuses anonymous pulls. The digest still pins the content.
ARG REGISTRY=docker.io/library
FROM ${REGISTRY}/debian:trixie-20261104-slim@sha256:a72b4433de1cf7d6bae0c4cee74d0547f58601a643b3375f070c51600d63b6b2

COPY snapshot.sources /etc/apt/sources.list.d/debian.sources

RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      xvfb=2:21.1.16-1.3+deb13u4 \
      xauth=1:1.1.2-1.1 \
      mesa-vulkan-drivers=25.0.7-2+deb13u1 \
      libgl1-mesa-dri=25.0.7-2+deb13u1 \
      libegl-mesa0=25.0.7-2+deb13u1 \
      libegl1=1.7.0-1+b2 \
      libgl1=1.7.0-1+b2 \
      libvulkan1=1.4.309.0-1 \
      libx11-6=2:1.8.12-1 \
      libx11-xcb1=2:1.8.12-1 \
      libxcursor1=1:1.2.3-1 \
      libxi6=2:1.8.2-1 \
      libxrandr2=2:1.5.4-1+b3 \
      libxkbcommon0=1.7.0-2 \
      libxkbcommon-x11-0=1.7.0-2 \
      fonts-dejavu-core=2.37-8 \
      xdotool=1:3.20160805.1-5.1 \
 && rm -rf /var/lib/apt/lists/*

# No user is created here. `cargo xtask gui-check` passes `--user` with the
# host user's id, so what the container writes to /out belongs to that user,
# and an unprivileged id when the host user is root. The default is the same
# unprivileged id, for a `docker run` by hand.
USER 65534:65534
WORKDIR /tmp
