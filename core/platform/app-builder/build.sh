#!/usr/bin/env bash
# Builds one Android app and puts it at /out/app.apk. The server tools give the values, each one checked there:
#   APP_DIR            the app's Gradle project under /src: mobile, portals/client/app or portals/tracker/app
#   APP_VERSION        1.2.3
#   APP_BUILD_NUMBER   a number that is higher for every newer version
#   HEAP_MB            memory for Gradle
#   APP_KIND, APP_ID, APP_NAME   which of the apps in `mobile` it is
# /cache keeps Gradle's downloads and the Android tools between builds, /keys the key that signs the apps.
set -euo pipefail
exec 2>&1

export HOME=/cache/home GRADLE_USER_HOME=/cache/gradle ANDROID_HOME=/cache/android
mkdir -p "$HOME" "$GRADLE_USER_HOME" "$ANDROID_HOME/licenses"
cp /opt/android-licenses/* "$ANDROID_HOME/licenses/"

# One key for every build of this server, made by the first one: a phone takes an update only when the same key signed it.
# No store takes these files; the keys of the stores are never on the server.
if [ ! -s /keys/apps.keystore ]; then
  umask 077
  head -c 24 /dev/urandom | base64 | tr -d '/+=\n' > /keys/password
  rm -f /keys/new.keystore
  keytool -genkeypair -keystore /keys/new.keystore -storetype PKCS12 -storepass:file /keys/password -alias dashapp \
    -keyalg RSA -keysize 3072 -validity 18250 -dname 'CN=DashApp server builds'
  mv /keys/new.keystore /keys/apps.keystore
  umask 022
fi
ANDROID_KEYSTORE_PASSWORD=$(cat /keys/password)
export ANDROID_KEYSTORE_PATH=/keys/apps.keystore ANDROID_KEY_ALIAS=dashapp ANDROID_KEYSTORE_PASSWORD
export ANDROID_KEY_PASSWORD=$ANDROID_KEYSTORE_PASSWORD

cd "/src/$APP_DIR"
bash gradlew --no-daemon --console=plain --max-workers=2 \
  "-Dorg.gradle.jvmargs=-Xmx${HEAP_MB}m -XX:MaxMetaspaceSize=1g -Dfile.encoding=UTF-8" \
  -Pkotlin.compiler.execution.strategy=in-process \
  :composeApp:assembleRelease "-PAPP_VERSION_NAME=$APP_VERSION" "-PAPP_BUILD_NUMBER=$APP_BUILD_NUMBER"

made=(composeApp/build/outputs/apk/release/*.apk)
[ ${#made[@]} -eq 1 ] && [ -f "${made[0]}" ] || { echo "Gradle made ${#made[@]} files, not one"; exit 1; }
case "${made[0]}" in *unsigned*) echo "The app was not signed"; exit 1 ;; esac
install -m 0644 "${made[0]}" /out/app.apk
