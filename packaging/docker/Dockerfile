# The server, from the executables a release already contains:
#
#   docker buildx build -f packaging/docker/Dockerfile --platform linux/amd64,linux/arm64 dist
#
# where dist/ holds linux/amd64/turbocord-server and linux/arm64/turbocord-server.
#
# Nothing runs on the target platform during the build, so it needs no emulation.
FROM --platform=$BUILDPLATFORM alpine:3.25 AS folders
RUN mkdir /data

# No shell, no package manager: only certificates and time zones.
FROM gcr.io/distroless/static-debian13:nonroot
ARG TARGETPLATFORM
COPY --chmod=755 ${TARGETPLATFORM}/turbocord-server /usr/local/bin/turbocord-server
# A new volume takes the owner of the folder it covers.
COPY --from=folders --chown=65532:65532 /data /data
# The configuration and the data are looked for here.
WORKDIR /data
VOLUME /data
EXPOSE 80 443 443/udp
ENTRYPOINT ["/usr/local/bin/turbocord-server"]
CMD ["run"]
