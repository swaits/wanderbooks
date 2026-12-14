FROM rust:1.100.1-trixie
RUN apt-get update && apt-get install -y --no-install-recommends \
    libfontconfig-dev libfreetype-dev libwayland-dev libx11-xcb-dev \
    libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev \
    && rm -rf /var/lib/apt/lists/*
