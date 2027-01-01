#!/usr/bin/env python3
"""Apply WinStream Android patches to the generated Tauri Android project."""

from pathlib import Path
import re
import struct
import sys
import zlib

ROOT = Path(__file__).resolve().parent.parent
ROOT_GRADLE_PATH = ROOT / "src-tauri/gen/android/build.gradle.kts"
BUILDSRC_GRADLE_PATH = ROOT / "src-tauri/gen/android/buildSrc/build.gradle.kts"
MANIFEST_PATH = ROOT / "src-tauri/gen/android/app/src/main/AndroidManifest.xml"
NSC_PATH = ROOT / "src-tauri/gen/android/app/src/main/res/xml/network_security_config.xml"
GRADLE_PATH = ROOT / "src-tauri/gen/android/app/build.gradle.kts"
PROGUARD_PATH = ROOT / "src-tauri/gen/android/app/proguard-rules.pro"
JAVA_ROOT = ROOT / "src-tauri/gen/android/app/src/main/java"
SRC_JAVA_DIR = ROOT / "android-native/java/com/winstream/desktop"
SRC_CS3_JAVA_DIR = ROOT / "android-native/java/com/lagradost"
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

    if re.search(r'android:banner="[^"]*"', text):
        text = re.sub(
            r'android:banner="[^"]*"',
            'android:banner="@drawable/tv_banner"',
            text,
            count=1,
        )
    else:
        text = re.sub(
            r"<application\b",
            '<application android:banner="@drawable/tv_banner"',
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

    if ROOT_GRADLE_PATH.exists():
        root_text = ROOT_GRADLE_PATH.read_text(encoding="utf-8")
        updated_root = re.sub(
            r"org\.jetbrains\.kotlin:kotlin-gradle-plugin:2\.[0-3]\.\d+",
            "org.jetbrains.kotlin:kotlin-gradle-plugin:2.4.0",
            root_text,
        )
        if "jitpack.io" not in updated_root:
            updated_root = re.sub(
                r"(mavenCentral\(\))",
                r'\1\n        maven("https://jitpack.io")',
                updated_root,
            )
        if updated_root != root_text:
            ROOT_GRADLE_PATH.write_text(updated_root, encoding="utf-8")
            print(f"Patched {ROOT_GRADLE_PATH} (Kotlin 2.4.0 + JitPack)")

    if BUILDSRC_GRADLE_PATH.exists():
        bs_text = BUILDSRC_GRADLE_PATH.read_text(encoding="utf-8")
        updated_bs = bs_text
        if "org.jetbrains.kotlin:kotlin-gradle-plugin" not in updated_bs:
            updated_bs = re.sub(
                r'(implementation\("com\.android\.tools\.build:gradle:[^"]+"\))',
                r'\1\n    implementation("org.jetbrains.kotlin:kotlin-gradle-plugin:2.4.0")',
                updated_bs,
                count=1,
            )
        if updated_bs != bs_text:
            BUILDSRC_GRADLE_PATH.write_text(updated_bs, encoding="utf-8")
            print(f"Patched {BUILDSRC_GRADLE_PATH} (Kotlin Gradle plugin 2.4.0)")

    if GRADLE_PATH.exists():
        gradle_text = GRADLE_PATH.read_text(encoding="utf-8")
        updated_gradle = re.sub(
            r'manifestPlaceholders\["usesCleartextTraffic"\]\s*=\s*"false"',
            'manifestPlaceholders["usesCleartextTraffic"] = "true"',
            gradle_text,
        )
        updated_gradle = updated_gradle.replace(
            "JavaVersion.VERSION_1_8", "JavaVersion.VERSION_11"
        )
        updated_gradle = updated_gradle.replace(
            "JvmTarget.JVM_1_8", "JvmTarget.JVM_11"
        )
        if "META-INF/INDEX.LIST" not in updated_gradle:
            packaging_block = (
                "    packaging {\n"
                "        resources {\n"
                "            excludes += listOf(\n"
                '                "META-INF/DEPENDENCIES",\n'
                '                "META-INF/LICENSE",\n'
                '                "META-INF/LICENSE.txt",\n'
                '                "META-INF/NOTICE",\n'
                '                "META-INF/NOTICE.txt",\n'
                '                "META-INF/INDEX.LIST",\n'
                '                "META-INF/versions/9/OSGI-INF/MANIFEST.MF",\n'
                "            )\n"
                "        }\n"
                "    }\n"
            )
            updated_gradle, count = re.subn(
                r"(\s*buildFeatures\s*\{)",
                "\n" + packaging_block + r"\1",
                updated_gradle,
                count=1,
            )
            if count == 0:
                updated_gradle = re.sub(
                    r"(compileOptions\s*\{[^}]*\})",
                    r"\1\n" + packaging_block,
                    updated_gradle,
                    count=1,
                    flags=re.DOTALL,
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
        if "com.github.recloudstream.cloudstream:library-android" not in updated_gradle:
            cs3_deps = (
                '\n    implementation("com.github.recloudstream.cloudstream:library-android:v4.9.1")'
                '\n    implementation("com.github.Blatzar:NiceHttp:0.4.18")'
                '\n    implementation("com.squareup.okhttp3:okhttp:5.3.2")'
                '\n    implementation("com.fasterxml.jackson.module:jackson-module-kotlin:2.13.1")'
                '\n    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.10.2")\n'
            )
            updated_gradle, count = re.subn(
                r'(implementation\("org\.jellyfin\.media3:media3-ffmpeg-decoder:[^"]+"\))',
                r"\1" + cs3_deps,
                updated_gradle,
                count=1,
            )
            if count == 0:
                updated_gradle, count = re.subn(
                    r"(dependencies\s*\{)",
                    r"\1" + cs3_deps,
                    updated_gradle,
                    count=1,
                )
            if count == 0:
                print(
                    "ERROR: Could not find dependencies {} block in build.gradle.kts",
                    file=sys.stderr,
                )
                sys.exit(1)
        else:
            missing_cs3 = []
            if "com.github.Blatzar:NiceHttp" not in updated_gradle:
                missing_cs3.append('    implementation("com.github.Blatzar:NiceHttp:0.4.18")')
            if "com.squareup.okhttp3:okhttp" not in updated_gradle:
                missing_cs3.append('    implementation("com.squareup.okhttp3:okhttp:5.3.2")')
            if "com.fasterxml.jackson.module:jackson-module-kotlin" not in updated_gradle:
                missing_cs3.append(
                    '    implementation("com.fasterxml.jackson.module:jackson-module-kotlin:2.13.1")'
                )
            if missing_cs3:
                updated_gradle = re.sub(
                    r'(implementation\("com\.github\.recloudstream\.cloudstream:library-android:[^"]+"\))',
                    r"\1\n" + "\n".join(missing_cs3),
                    updated_gradle,
                    count=1,
                )
        if updated_gradle != gradle_text:
            GRADLE_PATH.write_text(updated_gradle, encoding="utf-8")
            print(
                f"Patched {GRADLE_PATH} (Java 11 + packaging + Media3 1.5.1 + FFmpeg + CloudStream v4.9.1)"
            )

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
    cs3_marker = "-keep,includedescriptorclasses class com.lagradost.**"
    cs3_header = "# WinStream CloudStream .cs3 runtime host"
    cs3_rules = (
        "\n# WinStream CloudStream .cs3 runtime host (external DEX plugins link against exact bytecode signatures)\n"
        "-keep,includedescriptorclasses class com.lagradost.** { *; }\n"
        "-keep,includedescriptorclasses class kotlin.** { *; }\n"
        "-keep,includedescriptorclasses class kotlinx.** { *; }\n"
        "-keep,includedescriptorclasses class com.fasterxml.jackson.** { *; }\n"
        "-keep,includedescriptorclasses class org.jsoup.** { *; }\n"
        "-keep,includedescriptorclasses class com.fleeksoft.ksoup.** { *; }\n"
        "-keep,includedescriptorclasses class okhttp3.** { *; }\n"
        "-keep,includedescriptorclasses class okio.** { *; }\n"
        "-keep,includedescriptorclasses class org.mozilla.javascript.** { *; }\n"
        "-keep,includedescriptorclasses class io.ktor.** { *; }\n"
        "-keep,includedescriptorclasses class dev.whyoleg.cryptography.** { *; }\n"
        "-keep,includedescriptorclasses class org.schabi.newpipe.** { *; }\n"
        "-keep,includedescriptorclasses class org.json.** { *; }\n"
        "-keep,includedescriptorclasses class com.google.android.material.bottomsheet.** { *; }\n"
        "-keepclassmembers class com.winstream.desktop.CloudStreamBridge {\n"
        "  @android.webkit.JavascriptInterface <methods>;\n"
        "}\n"
        "-dontwarn com.lagradost.**\n"
        "-dontwarn kotlin.**\n"
        "-dontwarn kotlinx.**\n"
        "-dontwarn org.jsoup.**\n"
        "-dontwarn com.fleeksoft.ksoup.**\n"
        "-dontwarn org.mozilla.javascript.**\n"
        "-dontwarn com.fasterxml.jackson.**\n"
        "-dontwarn io.ktor.**\n"
        "-dontwarn org.schabi.newpipe.**\n"
        "-dontwarn dev.whyoleg.cryptography.**\n"
        "-dontwarn okhttp3.**\n"
        "-dontwarn okio.**\n"
        "-dontwarn java.lang.management.**\n"
        "-dontwarn javax.naming.**\n"
        "-dontwarn org.slf4j.**\n"
        "-dontwarn org.conscrypt.**\n"
        "-dontwarn org.bouncycastle.**\n"
        "-dontwarn org.openjsse.**\n"
        "-dontwarn sun.misc.**\n"
    )
    if cs3_marker not in updated_pg:
        if cs3_header in updated_pg:
            idx = updated_pg.index(cs3_header)
            updated_pg = updated_pg[:idx].rstrip() + "\n" + cs3_rules
        else:
            updated_pg = updated_pg.rstrip() + "\n" + cs3_rules
    if updated_pg != existing_pg:
        PROGUARD_PATH.parent.mkdir(parents=True, exist_ok=True)
        PROGUARD_PATH.write_text(updated_pg, encoding="utf-8")
        print(f"Patched {PROGUARD_PATH} (FFmpeg + AndroidPlayerBridge + CloudStream keep rules)")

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

    if SRC_CS3_JAVA_DIR.exists():
        cs3_count = 0
        for kt_file in sorted(SRC_CS3_JAVA_DIR.rglob("*.kt")):
            rel = kt_file.relative_to(SRC_CS3_JAVA_DIR)
            out_path = JAVA_ROOT / "com/lagradost" / rel
            out_path.parent.mkdir(parents=True, exist_ok=True)
            out_path.write_text(kt_file.read_text(encoding="utf-8"), encoding="utf-8")
            cs3_count += 1
        print(f"Installed {cs3_count} CloudStream compat Kotlin file(s) into {JAVA_ROOT / 'com/lagradost'}")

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

    dst_drawable_dir.mkdir(parents=True, exist_ok=True)
    tv_banner_path = dst_drawable_dir / "tv_banner.png"
    tv_banner_path.write_bytes(generate_tv_banner_png(320, 180))
    print(f"Generated Android TV launcher banner: {tv_banner_path}")


def generate_tv_banner_png(width: int, height: int) -> bytes:
    """Generate a clean 320x180 Obsidian + Indigo WinStream Android TV banner PNG."""
    rows = []
    cx, cy = 96, height // 2
    for y in range(height):
        row = bytearray([0])  # PNG filter type 0 (None)
        for x in range(width):
            # Subtle dark obsidian gradient background (#09090b -> #13131f)
            r = 9 + (x * 8) // width
            g = 9 + (y * 6) // height
            b = 14 + (x * 16) // width

            # Bottom indigo accent bar
            if y >= height - 5:
                r, g, b = 99, 102, 241
            else:
                # Rounded indigo emblem box at left (x in 56..136, y in 50..130)
                dx = abs(x - cx)
                dy = abs(y - cy)
                if dx <= 38 and dy <= 38 and (dx <= 28 or dy <= 28 or (dx - 28) ** 2 + (dy - 28) ** 2 <= 100):
                    r, g, b = 99, 102, 241
                    # White play triangle inside emblem
                    tx = x - (cx - 10)
                    ty = abs(y - cy)
                    if 0 <= tx <= 24 and ty <= (24 - tx) * 0.62:
                        r, g, b = 250, 250, 250
                # Stylized 'W' wordmark bars on right side of emblem
                elif 158 <= x <= 264 and 66 <= y <= 114:
                    rel_x = x - 158
                    rel_y = y - 66
                    # Clean geometric W + accent dot
                    in_left = abs(rel_x - (rel_y * 0.28)) <= 4.5
                    in_mid1 = abs(rel_x - (26 - rel_y * 0.26)) <= 4.2 and rel_y >= 14
                    in_mid2 = abs(rel_x - (26 + rel_y * 0.26)) <= 4.2 and rel_y >= 14
                    in_right = abs(rel_x - (52 - rel_y * 0.28)) <= 4.5
                    in_s_bar = (
                        68 <= rel_x <= 98
                        and (
                            rel_y <= 7
                            or 20 <= rel_y <= 27
                            or rel_y >= 41
                            or (rel_x <= 75 and rel_y <= 24)
                            or (rel_x >= 91 and rel_y >= 24)
                        )
                    )
                    if in_left or in_mid1 or in_mid2 or in_right:
                        r, g, b = 250, 250, 250
                    elif in_s_bar:
                        r, g, b = 165, 180, 252
            row.extend((r, g, b))
        rows.append(bytes(row))

    raw_data = b"".join(rows)

    def png_chunk(chunk_type: bytes, data: bytes) -> bytes:
        crc = zlib.crc32(chunk_type + data) & 0xFFFFFFFF
        return struct.pack(">I", len(data)) + chunk_type + data + struct.pack(">I", crc)

    ihdr = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    idat = zlib.compress(raw_data, level=9)
    return (
        b"\x89PNG\r\n\x1a\n"
        + png_chunk(b"IHDR", ihdr)
        + png_chunk(b"IDAT", idat)
        + png_chunk(b"IEND", b"")
    )


if __name__ == "__main__":
    main()
