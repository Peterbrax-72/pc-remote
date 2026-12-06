#!/usr/bin/env python3
"""Patch the generated Android manifest after `tauri android init`.

- adds the permissions the phone controller needs (network, camera for QR scan, vibrate, wake lock)
- allows plain ws:// to a PC on the local network (usesCleartextTraffic=true, also in release builds)
"""
import re
import sys
from pathlib import Path

MANIFEST = Path("src-tauri/gen/android/app/src/main/AndroidManifest.xml")

PERMISSIONS = [
    "android.permission.INTERNET",
    "android.permission.ACCESS_NETWORK_STATE",
    "android.permission.ACCESS_WIFI_STATE",
    "android.permission.CAMERA",
    "android.permission.VIBRATE",
    "android.permission.WAKE_LOCK",
]
FEATURES = ["android.hardware.camera", "android.hardware.camera.autofocus"]


def patch(xml: str) -> str:
    # permissions + optional camera features (so phones without a camera can still install)
    add = ""
    for p in PERMISSIONS:
        if f'android:name="{p}"' not in xml:
            add += f'    <uses-permission android:name="{p}" />\n'
    for f in FEATURES:
        if f'android:name="{f}"' not in xml:
            add += f'    <uses-feature android:name="{f}" android:required="false" />\n'
    if add:
        xml, n = re.subn(r"(<manifest\b[^>]*>\s*\n)", lambda m: m.group(1) + add, xml, count=1)
        if n != 1:
            raise SystemExit("::error::could not find <manifest> tag in AndroidManifest.xml")

    # cleartext traffic: the template uses a placeholder that is false for release builds
    if re.search(r'android:usesCleartextTraffic="[^"]*"', xml):
        xml = re.sub(r'android:usesCleartextTraffic="[^"]*"', 'android:usesCleartextTraffic="true"', xml)
    else:
        xml, n = re.subn(r"<application\b", '<application android:usesCleartextTraffic="true"', xml, count=1)
        if n != 1:
            raise SystemExit("::error::could not find <application> tag in AndroidManifest.xml")
    return xml


def main() -> None:
    if not MANIFEST.exists():
        sys.exit(f"::error::{MANIFEST} not found - did `tauri android init` run?")
    before = MANIFEST.read_text(encoding="utf-8")
    after = patch(before)
    MANIFEST.write_text(after, encoding="utf-8")
    print("Patched", MANIFEST, "(changed)" if before != after else "(already patched)")


if __name__ == "__main__":
    main()
