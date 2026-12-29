#!/bin/bash
# Signs a packed Mac app (tools/package.py) with a Developer ID, has Apple notarize it, staples the
# ticket to it and packs it again in place of the old zip.
#
#   SIGN_IDENTITY=... NOTARY_KEY=AuthKey.p8 NOTARY_KEY_ID=... NOTARY_ISSUER=... tools/sign_mac.sh ZIP
#
# With SIGN_IDENTITY=- it is signed for this machine only and not notarized: a try of the rest,
# hardened runtime and all. Nothing here prints who signed: the nightly's logs are public.
set -euo pipefail

package=${1:?usage: sign_mac.sh ZIP}
: "${SIGN_IDENTITY:?the name of a Developer ID Application identity, or -}"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

ditto -x -k "$package" "$work"
app="$work/EdgeSlicerRS.app"
[ -d "$app" ] || { echo "$package holds no EdgeSlicerRS.app" >&2; exit 1; }

stamp=--timestamp
[ "$SIGN_IDENTITY" = - ] && stamp=--timestamp=none
# One program in the bundle, so the bundle's signature is the only one. The hardened runtime is
# what Apple asks for; the app needs no exception from it.
codesign --force --options runtime "$stamp" --sign "$SIGN_IDENTITY" "$app" 2>"$work/codesign.log" ||
  { echo "codesign failed:" >&2; grep -v "$app: replacing" "$work/codesign.log" >&2; exit 1; }
codesign --verify --deep --strict "$app"
echo "signed"

if [ "$SIGN_IDENTITY" != - ]; then
  : "${NOTARY_KEY:?}" "${NOTARY_KEY_ID:?}" "${NOTARY_ISSUER:?}"
  auth=(--key "$NOTARY_KEY" --key-id "$NOTARY_KEY_ID" --issuer "$NOTARY_ISSUER")
  field() { plutil -extract "$1" raw -o - "$work/answer.json" 2>/dev/null || true; }
  ditto -c -k --keepParent "$app" "$work/submit.zip"
  for try in 1 2 3; do
    xcrun notarytool submit "$work/submit.zip" "${auth[@]}" --output-format json >"$work/answer.json" && break
    [ "$try" = 3 ] && { echo "Apple's notary service took no submission" >&2; exit 1; }
    sleep 60
  done
  id=$(field id)
  # Asked again and again, not `submit --wait`: that is one long connection, lost with any hiccup.
  until=$((SECONDS + ${NOTARY_MINUTES:-100} * 60))
  status="In Progress"
  while [ "$status" = "In Progress" ] || [ -z "$status" ]; do
    [ "$SECONDS" -lt "$until" ] || { echo "no answer from Apple's notary service in time" >&2; exit 1; }
    sleep 30
    status=
    xcrun notarytool info "$id" "${auth[@]}" --output-format json >"$work/answer.json" && status=$(field status) || true
  done
  echo "notarization: $status"
  if [ "$status" != Accepted ]; then
    xcrun notarytool log "$id" "${auth[@]}" >&2 || true
    exit 1
  fi
  xcrun stapler staple -q "$app"
  xcrun stapler validate -q "$app"
  spctl --assess --type execute "$app" || { echo "Gatekeeper does not take the app" >&2; exit 1; }
  echo "notarized, stapled, and taken by Gatekeeper"
fi

# ditto keeps the bundle whole, as in package.py.
ditto -c -k --keepParent "$app" "$work/signed.zip"
mv -f "$work/signed.zip" "$package"
echo "$package"
