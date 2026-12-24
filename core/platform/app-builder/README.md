# App builder

The image that builds DashApp's Android apps on DashApp's own server (`suryanshbusiness/dashapp-app-builder`). Tech's page
**App downloads** asks for a build, the [server tools](../workers/server-tools/README.md) start this image, and the finished APK
stays on the server in `/srv/dashapp-builds/<app>/<version>/`, with `build.json` (who, why, when, SHA-256) and `build.log`.

- **What it builds**: the twelve kinds of [`mobile`](../mobile/README.md) without a business of their own (the app asks for the
  business's code), the Client app and the Time Tracker for phones. The list is `apps.rs` of the server tools.
- **The apps of one business**, with its name and icon, are made in the Mobile Apps portal, which also sends them to the stores.
- **iPhone**: Apple's tools run on a Mac only, so no server of ours can make those files. The Mobile Apps portal has them made
  on GitHub's Macs once the keys of an Apple account are there.
- **The Time Tracker for computers** is made by its own workflow (`tracker-app.yml`), which puts the installers beside these.

[`build.sh`](build.sh) says which values it takes. Two Docker volumes stay between builds: `<project>-app-build-cache` (Gradle's
downloads and the Android tools, about 5 GB; may be deleted) and `<project>-app-build-keys` (the key that signs the apps;
without it phones must remove an app before they take a newer one).

`.github/workflows/app-builder.yml` makes the image and builds an app with it on every change; `main` publishes it.

```sh
docker build -f app-builder/Dockerfile -t dashapp-app-builder .     # from core/platform
mkdir -p /tmp/out && docker run --rm -v /tmp/out:/out -v app-cache:/cache -v app-keys:/keys -e APP_DIR=mobile -e APP_KIND=food \
  -e APP_ID=cloud.dashapp.food -e APP_NAME="DashApp Food" -e APP_VERSION=1.0.0 -e APP_BUILD_NUMBER=1 -e HEAP_MB=3072 dashapp-app-builder
```
