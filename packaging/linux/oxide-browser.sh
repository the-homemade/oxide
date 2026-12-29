#!/bin/sh
# Oxide launcher installed by the .deb and .rpm packages.
# The real binary lives in /opt/oxide-browser next to ui/ and assets/.
# OXIDE_RESOURCE_DIR is checked first by the browser, so the UI is found no
# matter which directory the browser is started from.
: "${OXIDE_RESOURCE_DIR:=/opt/oxide-browser}"
export OXIDE_RESOURCE_DIR
exec /opt/oxide-browser/oxide-browser "$@"
