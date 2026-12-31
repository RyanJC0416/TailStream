#!/usr/bin/env bash
set -euo pipefail

APP_PATH="${1:-/Applications/TailStream.app}"
CERT_NAME="${TAILSTREAM_SIGN_IDENTITY:-TailStream Dev}"

if security find-identity -p codesigning | grep -Fq "\"${CERT_NAME}\""; then
  echo "Signing ${APP_PATH} with persistent local cert: ${CERT_NAME}"
  codesign --force --deep --sign "${CERT_NAME}" "${APP_PATH}"
else
  echo "Cert '${CERT_NAME}' not found; falling back to ad-hoc signing"
  codesign --force --deep --sign - "${APP_PATH}"
fi
codesign -dr - "${APP_PATH}"
