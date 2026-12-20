#!/bin/bash
set -eu
cd "$(dirname "$0")"
export JAVA_HOME="${JAVA_HOME:-/Applications/Android Studio.app/Contents/jbr/Contents/Home}"
export ANDROID_HOME="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
if [ -x ./gradlew ]; then exec ./gradlew :app:assembleDebug; fi
exec gradle :app:assembleDebug
