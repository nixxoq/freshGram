FROM rockylinux:8

RUN dnf -q -y install dnf-plugins-core \
 && dnf config-manager --set-enabled powertools \
 && dnf -q -y install gcc-toolset-13-gcc-c++ gcc-toolset-13-binutils \
    curl git llvm-toolset lld cpio python3.11 \
 && dnf clean all

ENV RUSTUP_HOME=/usr/local/rustup \
    CARGO_HOME=/usr/local/cargo \
    PATH=/usr/local/cargo/bin:$PATH

RUN curl -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain stable \
 && rustup target add aarch64-unknown-linux-gnu wasm32-unknown-unknown \
 && chmod -R a+rX /usr/local/rustup /usr/local/cargo

RUN mkdir -p /sysroot/aarch64/usr/lib64 /sysroot/aarch64/usr/lib /tmp/rpms \
 && ln -s usr/lib64 /sysroot/aarch64/lib64 \
 && ln -s usr/lib /sysroot/aarch64/lib \
 && cd /tmp/rpms \
 && dnf -q download --forcearch=aarch64 glibc glibc-devel glibc-headers kernel-headers \
    libgcc gcc-toolset-13-gcc \
 && for rpm in *.rpm; do rpm2cpio "$rpm" | (cd /sysroot/aarch64 && cpio -idm --quiet); done \
 && rm -rf /tmp/rpms \
 && dnf clean all
