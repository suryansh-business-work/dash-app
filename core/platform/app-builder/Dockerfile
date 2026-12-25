# syntax=docker/dockerfile:1
# Builds the Android apps on DashApp's own server. The server tools (workers/server-tools) start this image when somebody
# asks for a build on Tech's App downloads page, and take the APK from /out. It holds the sources and no keys. See README.md.
#   docker build -f app-builder/Dockerfile -t dashapp-app-builder core/platform

# Only the licences of the Android tools: Gradle itself fetches the tools that the sources name, once, into /cache.
FROM eclipse-temurin:21-jdk-noble AS licences
RUN apt-get update && apt-get install -y --no-install-recommends unzip && rm -rf /var/lib/apt/lists/*
ADD https://dl.google.com/android/repository/commandlinetools-linux-13114758_latest.zip /tools.zip
RUN unzip -q /tools.zip -d /tools \
    && { yes || true; } | /tools/cmdline-tools/bin/sdkmanager --sdk_root=/sdk --licenses >/dev/null \
    && test -s /sdk/licenses/android-sdk-license

FROM eclipse-temurin:21-jdk-noble
COPY --from=licences /sdk/licenses /opt/android-licenses
WORKDIR /src
COPY sdui/kotlin ./sdui/kotlin
COPY mobile ./mobile
COPY portals/client/app ./portals/client/app
COPY portals/tracker/app ./portals/tracker/app
COPY app-builder/build.sh /usr/local/bin/build-app
ARG COMMIT=
LABEL org.opencontainers.image.revision=$COMMIT
VOLUME ["/cache", "/keys", "/out"]
ENTRYPOINT ["bash", "/usr/local/bin/build-app"]
