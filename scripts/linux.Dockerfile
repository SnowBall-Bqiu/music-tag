FROM rust:1.96-bookworm AS tools
RUN sed -i 's|http://deb.debian.org|https://deb.debian.org|g' /etc/apt/sources.list.d/debian.sources && \
    apt-get -o Acquire::Retries=2 update && \
    apt-get install -y --no-install-recommends cmake

FROM tools AS libraries
WORKDIR /deps
COPY .build/downloads/*.tar.gz ./
ARG JOBS=8
RUN echo 'bb329a0a2cd0274d05519d61c667c062e06990d72e125ee2dfa8de64f0119d16  zlib-1.3.2.tar.gz' | sha256sum -c - && \
    echo '3ca2d8afaa7f1cf7f6ed10e511ebc368bfacd6dcaa3dbfa690b89e502e8963dc  taglib-2.3.2.tar.gz' | sha256sum -c - && \
    tar xzf zlib-1.3.2.tar.gz && tar xzf taglib-2.3.2.tar.gz && \
    cmake -S zlib-1.3.2 -B zlib-build -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX=/deps/install \
        -DCMAKE_POSITION_INDEPENDENT_CODE=ON -DZLIB_BUILD_SHARED=OFF -DZLIB_BUILD_TESTING=OFF && \
    cmake --build zlib-build --parallel "$JOBS" && cmake --install zlib-build && \
    cmake -S taglib-2.3.2 -B taglib-build -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX=/deps/install \
        -DCMAKE_POSITION_INDEPENDENT_CODE=ON -DBUILD_SHARED_LIBS=OFF -DBUILD_TESTING=OFF \
        -DBUILD_BINDINGS=OFF -DBUILD_EXAMPLES=OFF -DWITH_ZLIB=ON -DZLIB_USE_STATIC_LIBS=ON -DZLIB_ROOT=/deps/install && \
    cmake --build taglib-build --parallel "$JOBS" && cmake --install taglib-build

FROM libraries AS bridge
COPY native/taglib-bridge /bridge
RUN cmake -S /bridge -B bridge-build -DCMAKE_BUILD_TYPE=Release \
        -DTAGLIB_ROOT=/deps/install -DZLIB_ROOT=/deps/install -DZLIB_USE_STATIC_LIBS=ON && \
    cmake --build bridge-build --parallel "$JOBS" && \
    strip --strip-unneeded bridge-build/libmusic_tag_native.so

FROM rust:1.96-bookworm AS source
ARG JOBS=8
WORKDIR /src
COPY Cargo.toml Cargo.lock COPYRIGHT.md COPYRIGHT.en.md ./
COPY crates crates

FROM source AS cli
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target,id=riffden-linux-amd64,sharing=locked \
    cargo build --release --locked --jobs "$JOBS" --bin music-tag-cli && \
    install -Dm755 target/release/music-tag-cli /out/music-tag-cli && \
    cargo tree --offline --workspace --locked --edges normal --prefix none --format '{p} | {l}' > /tmp/tree && \
    (echo 'Rust dependencies (including proc macros)' && sed '/^music-tag-/d; s/ (\*)$//' /tmp/tree | LC_ALL=C sort -u) > /out/DEPENDENCIES.txt && \
    test -s /out/DEPENDENCIES.txt

FROM source AS tests
COPY --from=bridge /deps/bridge-build/libmusic_tag_native.so /deps/libmusic_tag_native.so
COPY --from=bridge /deps/taglib-2.3.2/tests/data /deps/fixtures
ENV MUSIC_TAG_NATIVE_PATH=/deps/libmusic_tag_native.so MUSIC_TAG_TAGLIB_FIXTURES=/deps/fixtures
# Only synthetic audio and the upstream TagLib fixtures are allowed in this build.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    cargo fetch --locked --target x86_64-unknown-linux-gnu
RUN --network=none --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target,id=riffden-linux-amd64-tests,sharing=locked \
    RIFFDEN_CREDENTIAL_DIR=/tmp/test-credentials cargo test --offline --locked --jobs "$JOBS" --workspace --no-fail-fast -- \
        --include-ignored --skip four_flac_copies --skip live_search_details_and_artwork

FROM rust:1.96-bookworm AS bundle
WORKDIR /publish/MusicTag-Linux-x64
COPY --from=cli /out/music-tag-cli /out/DEPENDENCIES.txt ./
COPY --from=tests /deps/libmusic_tag_native.so ./
COPY --from=bridge /deps/taglib-2.3.2/COPYING.LGPL /deps/taglib-2.3.2/COPYING.MPL /deps/taglib-2.3.2/AUTHORS ./licenses/TagLib/
COPY --from=bridge /deps/taglib-2.3.2/3rdparty/utfcpp/LICENSE ./licenses/utfcpp/
COPY --from=bridge /deps/zlib-1.3.2/LICENSE ./licenses/zlib/
COPY crates/music-tag-core/licenses/opencc-fmmseg/ ./licenses/OpenCC/
COPY skills/riffden/ ./skills/riffden/
COPY scripts/linux-usage.md ./README.md
COPY LICENSE COPYRIGHT.md COPYRIGHT.en.md PRIVACY.md scripts/THIRD-PARTY-NOTICES.txt ./
COPY scripts/receipt_schema.py scripts/test-linux.py scripts/test-portable.py scripts/test-protection.py scripts/test-formats.py /tests/
COPY docs/riffden-audit-repro.py /docs/
COPY --from=tests /deps/fixtures/ /tests/fixtures/
COPY crates/music-tag-taglib/tests/fixtures/synthetic.tak /tests/fixtures/synthetic.tak
WORKDIR /publish
RUN chmod 755 MusicTag-Linux-x64/music-tag-cli && \
    find MusicTag-Linux-x64 -type f ! -name music-tag-cli -exec chmod 644 {} + && \
    tar --sort=name --mtime=@0 --owner=0 --group=0 -czf MusicTag-Linux-x64.tar.gz MusicTag-Linux-x64 && \
    sha256sum MusicTag-Linux-x64.tar.gz > MusicTag-Linux-x64.tar.gz.sha256
USER nobody
RUN --network=none python3 /tests/test-linux.py /publish/MusicTag-Linux-x64.tar.gz /tests/fixtures/synthetic.tak
RUN --network=none mkdir /tmp/release && tar -xzf MusicTag-Linux-x64.tar.gz -C /tmp/release && \
    python3 /tests/test-portable.py /tmp/release/MusicTag-Linux-x64/music-tag-cli /tests/fixtures/synthetic.tak /tests/fixtures/lame_cbr.mp3

RUN --network=none python3 /tests/test-protection.py /tmp/release/MusicTag-Linux-x64/music-tag-cli /tests/fixtures/synthetic.tak /tests/fixtures/lame_cbr.mp3
RUN --network=none python3 /docs/riffden-audit-repro.py /tmp/release/MusicTag-Linux-x64/music-tag-cli --strict --during-write --fixtures /tests/fixtures/synthetic.tak /tests/fixtures/lame_cbr.mp3

RUN --network=none python3 /tests/test-formats.py /tmp/release/MusicTag-Linux-x64/music-tag-cli /tests/fixtures /tests/fixtures/synthetic.tak

FROM scratch AS artifacts
COPY --from=bundle /publish/ /
