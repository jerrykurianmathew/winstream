#!/usr/bin/env python3
"""Apply WinStream Android patches to the generated Tauri Android project."""

from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parent.parent
MANIFEST_PATH = ROOT / "src-tauri/gen/android/app/src/main/AndroidManifest.xml"
NSC_PATH = ROOT / "src-tauri/gen/android/app/src/main/res/xml/network_security_config.xml"
GRADLE_PATH = ROOT / "src-tauri/gen/android/app/build.gradle.kts"
PROGUARD_PATH = ROOT / "src-tauri/gen/android/app/proguard-rules.pro"
JAVA_ROOT = ROOT / "src-tauri/gen/android/app/src/main/java"
SRC_JAVA_DIR = ROOT / "android-native/java/com/winstream/desktop"
SRC_LAYOUT = ROOT / "android-native/res/layout/activity_player.xml"
DST_LAYOUT = ROOT / "src-tauri/gen/android/app/src/main/res/layout/activity_player.xml"


def main() -> None:
    if not MANIFEST_PATH.exists():
        print(f"ERROR: {MANIFEST_PATH} not found. Run 'tauri android init' first.", file=sys.stderr)
        sys.exit(1)

    text = MANIFEST_PATH.read_text(encoding="utf-8")

    features = []
    if "android.hardware.touchscreen" not in text:
        features.append(
            '    <uses-feature android:name="android.hardware.touchscreen" android:required="false" />'
        )
    if "android.software.leanback" not in text:
        features.append(
            '    <uses-feature android:name="android.software.leanback" android:required="false" />'
        )
    if features:
        block = "\n".join(features) + "\n"
        text = re.sub(r"(<application\b)", block + r"\1", text, count=1)

    if "android.intent.category.LEANBACK_LAUNCHER" not in text:
        text = re.sub(
            r'(<category\s+android:name="android\.intent\.category\.LAUNCHER"\s*/>)',
            r'\1\n                <category android:name="android.intent.category.LEANBACK_LAUNCHER" />',
            text,
            count=1,
        )

    if re.search(r'android:usesCleartextTraffic="[^"]*"', text):
        text = re.sub(
            r'android:usesCleartextTraffic="[^"]*"',
            'android:usesCleartextTraffic="true"',
            text,
            count=1,
        )
    else:
        text = re.sub(
            r"<application\b",
            '<application android:usesCleartextTraffic="true"',
            text,
            count=1,
        )

    if re.search(r'android:networkSecurityConfig="[^"]*"', text):
        text = re.sub(
            r'android:networkSecurityConfig="[^"]*"',
            'android:networkSecurityConfig="@xml/network_security_config"',
            text,
            count=1,
        )
    else:
        text = re.sub(
            r"<application\b",
            '<application android:networkSecurityConfig="@xml/network_security_config"',
            text,
            count=1,
        )

    if "PlayerActivity" not in text:
        player_activity_xml = (
            "        <activity\n"
            '            android:name=".PlayerActivity"\n'
            '            android:configChanges="orientation|screenSize|smallestScreenSize|screenLayout|keyboard|keyboardHidden|navigation"\n'
            '            android:exported="false"\n'
            '            android:launchMode="singleTop"\n'
            '            android:screenOrientation="sensorLandscape"\n'
            '            android:supportsPictureInPicture="true"\n'
            '            android:theme="@style/Theme.AppCompat.NoActionBar" />\n'
        )
        text = re.sub(r"(</application>)", player_activity_xml + r"\1", text, count=1)
    elif 'supportsPictureInPicture' not in text:
        text = re.sub(
            r'(android:name="\.PlayerActivity"[^>]*?)(/?>)',
            r'\1\n            android:supportsPictureInPicture="true" \2',
            text,
            count=1,
            flags=re.DOTALL,
        )

    MANIFEST_PATH.write_text(text, encoding="utf-8")
    print(f"Patched {MANIFEST_PATH}")

    NSC_PATH.parent.mkdir(parents=True, exist_ok=True)
    nsc_xml = (
        '<?xml version="1.0" encoding="utf-8"?>\n'
        "<network-security-config>\n"
        '    <base-config cleartextTrafficPermitted="true">\n'
        "        <trust-anchors>\n"
        '            <certificates src="system" />\n'
        "        </trust-anchors>\n"
        "    </base-config>\n"
        "</network-security-config>\n"
    )
    NSC_PATH.write_text(nsc_xml, encoding="utf-8")
    print(f"Wrote {NSC_PATH}")

    if GRADLE_PATH.exists():
        gradle_text = GRADLE_PATH.read_text(encoding="utf-8")
        updated_gradle = re.sub(
            r'manifestPlaceholders\["usesCleartextTraffic"\]\s*=\s*"false"',
            'manifestPlaceholders["usesCleartextTraffic"] = "true"',
            gradle_text,
        )
        if "androidx.media3:media3-exoplayer" not in updated_gradle:
            media3_deps = (
                '\n    implementation("androidx.media3:media3-exoplayer:1.5.1")'
                '\n    implementation("androidx.media3:media3-exoplayer-hls:1.5.1")'
                '\n    implementation("androidx.media3:media3-exoplayer-dash:1.5.1")'
                '\n    implementation("androidx.media3:media3-ui:1.5.1")\n'
            )
            updated_gradle, count = re.subn(
                r"(dependencies\s*\{)",
                r"\1" + media3_deps,
                updated_gradle,
                count=1,
            )
            if count == 0:
                print(
                    "ERROR: Could not find dependencies {} block in build.gradle.kts",
                    file=sys.stderr,
                )
                sys.exit(1)
        if "org.jellyfin.media3:media3-ffmpeg-decoder" not in updated_gradle:
            ffmpeg_dep = (
                '\n    implementation("org.jellyfin.media3:media3-ffmpeg-decoder:1.5.0+1")\n'
            )
            updated_gradle, count = re.subn(
                r'(implementation\("androidx\.media3:media3-ui:1\.5\.1"\))',
                r"\1" + ffmpeg_dep,
                updated_gradle,
                count=1,
            )
            if count == 0:
                updated_gradle, count = re.subn(
                    r"(dependencies\s*\{)",
                    r"\1" + ffmpeg_dep,
                    updated_gradle,
                    count=1,
                )
            if count == 0:
                print(
                    "ERROR: Could not find dependencies {} block in build.gradle.kts",
                    file=sys.stderr,
                )
                sys.exit(1)
        if updated_gradle != gradle_text:
            GRADLE_PATH.write_text(updated_gradle, encoding="utf-8")
            print(f"Patched {GRADLE_PATH} (usesCleartextTraffic + Media3 1.5.1 + FFmpeg decoder)")

    pg_marker = "androidx.media3.decoder.ffmpeg.FfmpegAudioRenderer"
    pg_rules = (
        "\n# WinStream Media3 FFmpeg audio decoder (AC-3 / E-AC-3 / Atmos / DTS / TrueHD)\n"
        "-keep class androidx.media3.decoder.ffmpeg.FfmpegAudioRenderer { *; }\n"
        "-keep class androidx.media3.decoder.ffmpeg.FfmpegLibrary { *; }\n"
        "-keep class androidx.media3.decoder.ffmpeg.FfmpegAudioDecoder { *; }\n"
    )
    existing_pg = PROGUARD_PATH.read_text(encoding="utf-8") if PROGUARD_PATH.exists() else ""
    updated_pg = existing_pg
    if pg_marker not in updated_pg:
        updated_pg = updated_pg.rstrip() + "\n" + pg_rules
    bridge_marker = "com.winstream.desktop.AndroidPlayerBridge"
    bridge_rules = (
        "\n# WinStream JS <-> Android bridge\n"
        "-keepclassmembers class com.winstream.desktop.AndroidPlayerBridge {\n"
        "  @android.webkit.JavascriptInterface <methods>;\n"
        "}\n"
    )
    if bridge_marker not in updated_pg:
        updated_pg = updated_pg.rstrip() + "\n" + bridge_rules
    if updated_pg != existing_pg:
        PROGUARD_PATH.parent.mkdir(parents=True, exist_ok=True)
        PROGUARD_PATH.write_text(updated_pg, encoding="utf-8")
        print(f"Patched {PROGUARD_PATH} (FFmpeg decoder + AndroidPlayerBridge keep rules)")

    matches = list(JAVA_ROOT.rglob("MainActivity.kt"))
    if not matches:
        print(f"ERROR: MainActivity.kt not found under {JAVA_ROOT}", file=sys.stderr)
        sys.exit(1)

    dest_java_dir = matches[0].parent
    orig = matches[0].read_text(encoding="utf-8")
    pkg_match = re.search(r"^\s*(package\s+[^\r\n]+)", orig, flags=re.MULTILINE)
    if not pkg_match:
        print(f"ERROR: Could not find package declaration in {matches[0]}", file=sys.stderr)
        sys.exit(1)
    package_line = pkg_match.group(1).strip()

    for kt_file in sorted(SRC_JAVA_DIR.glob("*.kt")):
        kt_text = kt_file.read_text(encoding="utf-8")
        kt_text = re.sub(
            r"^\s*package\s+[^\r\n]+",
            package_line,
            kt_text,
            count=1,
            flags=re.MULTILINE,
        )
        out_path = dest_java_dir / kt_file.name
        out_path.write_text(kt_text, encoding="utf-8")
        print(f"Installed Kotlin source: {out_path}")

    DST_LAYOUT.parent.mkdir(parents=True, exist_ok=True)
    DST_LAYOUT.write_text(SRC_LAYOUT.read_text(encoding="utf-8"), encoding="utf-8")
    print(f"Installed layout: {DST_LAYOUT}")

    src_drawable_dir = ROOT / "android-native/res/drawable"
    dst_drawable_dir = ROOT / "src-tauri/gen/android/app/src/main/res/drawable"
    if src_drawable_dir.exists():
        dst_drawable_dir.mkdir(parents=True, exist_ok=True)
        count = 0
        for xml_file in sorted(src_drawable_dir.glob("*.xml")):
            (dst_drawable_dir / xml_file.name).write_text(
                xml_file.read_text(encoding="utf-8"), encoding="utf-8"
            )
            count += 1
        print(f"Installed {count} drawable resource(s) into {dst_drawable_dir}")


if __name__ == "__main__":
    main()
