# chapter-view MCP server for a public host (needed for Claude mobile, claude.ai and ChatGPT).
# Build:  docker build -t chapter-view .
# Run:    docker run -p 3001:3001 -v chapter-view-data:/data \
#           -e CHAPTER_VIEW_AUTH_SECRET=<32+ random chars> -e CHAPTER_VIEW_USERS=owner:<password> \
#           -e CHAPTER_VIEW_PUBLIC_URL=https://<your-domain> chapter-view
#
# There is no VOLUME line on purpose: Railway rejects it. Mount a volume at /data instead.
# Railway mounts volumes as root, so set RAILWAY_RUN_UID=0 there (see README).
FROM rust:1-slim AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock rustfmt.toml ./
COPY src ./src
COPY assets ./assets
RUN cargo build --release --locked

FROM debian:stable-slim
RUN useradd --system --uid 10001 cv && mkdir /data && chown cv /data
COPY --from=build /src/target/release/chapter-view /usr/local/bin/chapter-view
USER cv
ENV CHAPTER_VIEW_DATA=/data/data.json PORT=3001
EXPOSE 3001
# Bind to all interfaces; the platform's proxy gives the public HTTPS URL.
CMD ["sh", "-c", "exec chapter-view --http --host 0.0.0.0 --port ${PORT}"]
