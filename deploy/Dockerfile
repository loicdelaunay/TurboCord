# Build from the root of the repository:
#   docker build -f deploy/Dockerfile -t turbocord-server .
FROM rust:1-slim-bookworm AS build
RUN apt-get update && apt-get install -y --no-install-recommends gcc libc6-dev cmake
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p turbocord-server \
 && install -D target/release/turbocord-server /out/usr/local/bin/turbocord-server \
 && mkdir -p /out/data

FROM gcr.io/distroless/cc-debian12:nonroot
# /data belongs to the unprivileged user, and so do volumes created from it.
COPY --from=build --chown=nonroot:nonroot /out /
ENV TURBOCORD_DATA_DIR=/data
WORKDIR /data
VOLUME /data
# UDP is for voice.
EXPOSE 80 443 443/udp
ENTRYPOINT ["turbocord-server"]
CMD ["run"]
