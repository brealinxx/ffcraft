#!/usr/bin/env bash
# Explicit user/CI entry point; doctor.py never invokes this script.
set -euo pipefail

printf '%s\n' 'Installing GPUI build libraries, fonts and media tools using sudo.'
sudo apt-get -o APT::Update::Error-Mode=any update
sudo apt-get install -y build-essential clang lld llvm cmake ninja-build pkg-config \
  libfontconfig-dev libwayland-dev libxkbcommon-x11-dev libx11-xcb-dev \
  libssl-dev libzstd-dev libasound2-dev libvulkan-dev libvulkan1 vulkan-tools \
  vulkan-validationlayers libxcb-shape0-dev libxcb-xfixes0-dev \
  libxkbcommon-dev libx11-dev fonts-noto-cjk ffmpeg \
  nasm libclang-dev libx264-dev libx265-dev libvpx-dev libaom-dev libwebp-dev \
  libvorbis-dev libmp3lame-dev libopus-dev zlib1g-dev \
  libglib2.0-bin xdg-desktop-portal xdg-desktop-portal-gtk
