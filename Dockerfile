# syntax=docker/dockerfile:1

FROM rust:1-alpine AS build
RUN apk add --no-cache gcc musl-dev
WORKDIR /app
COPY .cargo ./.cargo
COPY Cargo.toml Cargo.lock ./
RUN mkdir src \
  && touch src/lib.rs \
  && echo 'fn main() {}' > src/main.rs \
  && cargo build --release --locked \
  && rm -rf src
COPY src ./src
RUN touch src/lib.rs src/main.rs \
  && cargo build --release --locked

FROM alpine:3 AS runtime
RUN apk add --no-cache ca-certificates su-exec \
  && addgroup -g 1000 node \
  && adduser -D -u 1000 -G node node \
  && mkdir /data \
  && chown node:node /data
ENV MCP_TRANSPORT=http \
    PORT=3001 \
    PAPERLESS_MCP_DATA=/data
COPY --from=build /app/target/release/paperless-mcp /usr/local/bin/paperless-mcp
COPY docker-entrypoint.sh /usr/local/bin/
VOLUME ["/data"]
EXPOSE 3001
ENTRYPOINT ["docker-entrypoint.sh"]
CMD ["paperless-mcp"]
