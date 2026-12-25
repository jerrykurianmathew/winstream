param(
    [switch]$CleanInit
)

$ErrorActionPreference = "Stop"

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
Set-Location $RepoRoot

function Resolve-JdkHome {
    if ($env:JAVA_HOME -and (Test-Path (Join-Path $env:JAVA_HOME "bin\java.exe"))) {
        return $env:JAVA_HOME
    }
    $userJava = [Environment]::GetEnvironmentVariable("JAVA_HOME", "User")
    if ($userJava -and (Test-Path (Join-Path $userJava "bin\java.exe"))) {
        return $userJava
    }
    $candidates = @(
        "C:\Program Files\Eclipse Adoptium\jdk-17*",
        "C:\Program Files\Java\jdk-17*",
        "$env:LOCALAPPDATA\Programs\jdk-17*"
    )
    foreach ($pattern in $candidates) {
        $match = Get-ChildItem -Path $pattern -Directory -ErrorAction SilentlyContinue | Sort-Object Name -Descending | Select-Object -First 1
        if ($match -and (Test-Path (Join-Path $match.FullName "bin\java.exe"))) {
            return $match.FullName
        }
    }
    throw "JDK 17 not found. Install with: winget install --id EclipseAdoptium.Temurin.17.JDK -e"
}

function Resolve-AndroidHome {
    if ($env:ANDROID_HOME -and (Test-Path $env:ANDROID_HOME)) {
        return $env:ANDROID_HOME
    }
    $userAndroid = [Environment]::GetEnvironmentVariable("ANDROID_HOME", "User")
    if ($userAndroid -and (Test-Path $userAndroid)) {
        return $userAndroid
    }
    $defaultSdk = Join-Path $env:LOCALAPPDATA "Android\Sdk"
    if (Test-Path $defaultSdk) {
        return $defaultSdk
    }
    throw "Android SDK not found at $defaultSdk."
}

function Resolve-NdkHome([string]$AndroidHome) {
    if ($env:NDK_HOME -and (Test-Path $env:NDK_HOME)) {
        return $env:NDK_HOME
    }
    $userNdk = [Environment]::GetEnvironmentVariable("NDK_HOME", "User")
    if ($userNdk -and (Test-Path $userNdk)) {
        return $userNdk
    }
    $ndkDir = Join-Path $AndroidHome "ndk"
    if (Test-Path $ndkDir) {
        $match = Get-ChildItem -Path $ndkDir -Directory -ErrorAction SilentlyContinue | Sort-Object Name -Descending | Select-Object -First 1
        if ($match) {
            return $match.FullName
        }
    }
    throw "Android NDK not found under $ndkDir."
}

$env:JAVA_HOME = Resolve-JdkHome
$env:ANDROID_HOME = Resolve-AndroidHome
$env:ANDROID_SDK_ROOT = $env:ANDROID_HOME
$env:NDK_HOME = Resolve-NdkHome $env:ANDROID_HOME
$env:PATH = "$env:JAVA_HOME\bin;$env:ANDROID_HOME\platform-tools;$env:PATH"

function Resolve-LibClangPath {
    if ($env:LIBCLANG_PATH -and (Test-Path (Join-Path $env:LIBCLANG_PATH "libclang.dll"))) {
        return $env:LIBCLANG_PATH
    }
    $candidates = @(
        "C:\Program Files\LLVM\bin",
        "C:\Program Files (x86)\LLVM\bin"
    )
    foreach ($dir in $candidates) {
        if (Test-Path (Join-Path $dir "libclang.dll")) {
            return $dir
        }
    }
    $vsClang = Get-ChildItem -Path "C:\Program Files\Microsoft Visual Studio\*\*\VC\Tools\Llvm\x64\bin\libclang.dll" -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($vsClang) {
        return $vsClang.DirectoryName
    }
    throw "libclang.dll not found (required for rquickjs Android bindgen). Install with: winget install --id LLVM.LLVM -e"
}

$env:LIBCLANG_PATH = Resolve-LibClangPath
$NdkSysroot = (Join-Path $env:NDK_HOME "toolchains\llvm\prebuilt\windows-x86_64\sysroot").Replace("\", "/")
$LlvmRoot = Split-Path $env:LIBCLANG_PATH -Parent
$ClangResDirObj = Get-ChildItem -Path (Join-Path $LlvmRoot "lib\clang") -Directory -ErrorAction SilentlyContinue | Sort-Object Name -Descending | Select-Object -First 1
$ExtraClangArgs = "--target=aarch64-linux-android24 --sysroot=`"$NdkSysroot`""
if ($ClangResDirObj) {
    $ClangResDir = $ClangResDirObj.FullName.Replace("\", "/")
    $ExtraClangArgs = "$ExtraClangArgs -resource-dir=`"$ClangResDir`""
}
$env:BINDGEN_EXTRA_CLANG_ARGS_aarch64_linux_android = $ExtraClangArgs

Write-Host "JAVA_HOME    = $env:JAVA_HOME" -ForegroundColor Cyan
Write-Host "ANDROID_HOME = $env:ANDROID_HOME" -ForegroundColor Cyan
Write-Host "NDK_HOME     = $env:NDK_HOME" -ForegroundColor Cyan
Write-Host "LIBCLANG     = $env:LIBCLANG_PATH" -ForegroundColor Cyan
Write-Host "CLANG_ARGS   = $env:BINDGEN_EXTRA_CLANG_ARGS_aarch64_linux_android" -ForegroundColor Cyan

$GenAndroid = Join-Path $RepoRoot "src-tauri\gen\android"
if ($CleanInit -and (Test-Path $GenAndroid)) {
    Write-Host "Removing existing $GenAndroid for clean init..." -ForegroundColor Yellow
    Remove-Item -Recurse -Force $GenAndroid
}
if (-not (Test-Path $GenAndroid)) {
    Write-Host "Initializing Tauri Android project..." -ForegroundColor Green
    & npx.cmd tauri android init --ci
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

Write-Host "Patching Android project (Manifest, Media3 ExoPlayer, Kotlin sources)..." -ForegroundColor Green
& python (Join-Path $PSScriptRoot "patch-android-project.py")
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "Building Android ARM64 APK..." -ForegroundColor Green
& npx.cmd tauri android build --apk --target aarch64
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$BuildTools = Get-ChildItem -Path (Join-Path $env:ANDROID_HOME "build-tools") -Directory | Sort-Object Name -Descending | Select-Object -First 1
if (-not $BuildTools) {
    throw "No Android build-tools found under $env:ANDROID_HOME\build-tools"
}
$ZipAlign = Join-Path $BuildTools.FullName "zipalign.exe"
$ApkSigner = Join-Path $BuildTools.FullName "apksigner.bat"
$KeyTool = Join-Path $env:JAVA_HOME "bin\keytool.exe"

$ApkSearchRoot = Join-Path $GenAndroid "app\build\outputs\apk"
$SrcApk = Get-ChildItem -Path $ApkSearchRoot -Recurse -Filter "*.apk" | Sort-Object FullName | Select-Object -First 1
if (-not $SrcApk) {
    throw "No APK found under $ApkSearchRoot"
}

$OutDir = Join-Path $RepoRoot "dist-android"
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$AlignedApk = Join-Path $OutDir "aligned.apk"
$OutApk = Join-Path $OutDir "WinStream-android-arm64.apk"

Write-Host "Aligning APK..." -ForegroundColor Green
& $ZipAlign -f -p 4 $SrcApk.FullName $AlignedApk
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$KeystoreDir = Join-Path $env:USERPROFILE ".winstream"
New-Item -ItemType Directory -Force -Path $KeystoreDir | Out-Null
$ReleaseKeystore = if ($env:WINSTREAM_ANDROID_KEYSTORE) {
    $env:WINSTREAM_ANDROID_KEYSTORE
} else {
    Join-Path $KeystoreDir "winstream-release.keystore"
}

if ((Test-Path $ReleaseKeystore) -and $env:WINSTREAM_ANDROID_KEYSTORE_PASSWORD) {
    $KeystorePath = $ReleaseKeystore
    $StorePass = $env:WINSTREAM_ANDROID_KEYSTORE_PASSWORD
    $KeyAlias = if ($env:WINSTREAM_ANDROID_KEY_ALIAS) { $env:WINSTREAM_ANDROID_KEY_ALIAS } else { "winstream" }
    $KeyPass = if ($env:WINSTREAM_ANDROID_KEY_PASSWORD) { $env:WINSTREAM_ANDROID_KEY_PASSWORD } else { $StorePass }
    Write-Host "Signing APK with release keystore ($KeystorePath, alias '$KeyAlias')..." -ForegroundColor Green
} else {
    $KeystorePath = Join-Path $KeystoreDir "winstream-local.keystore"
    $StorePass = "winstream"
    $KeyAlias = "winstream"
    $KeyPass = "winstream"
    if (-not (Test-Path $KeystorePath)) {
        Write-Host "Creating persistent local signing keystore at $KeystorePath..." -ForegroundColor Yellow
        & $KeyTool -genkeypair -v `
            -keystore $KeystorePath `
            -storepass $StorePass `
            -keypass $KeyPass `
            -alias $KeyAlias `
            -keyalg RSA `
            -keysize 2048 `
            -validity 10000 `
            -dname "CN=WinStream Local, O=WinStream, C=US"
        if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    }
    Write-Host "Signing APK with local keystore ($KeystorePath)..." -ForegroundColor Green
}

& $ApkSigner sign `
    --ks $KeystorePath `
    --ks-pass "pass:$StorePass" `
    --ks-key-alias $KeyAlias `
    --key-pass "pass:$KeyPass" `
    --out $OutApk `
    $AlignedApk
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

& $ApkSigner verify $OutApk
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Remove-Item -Force $AlignedApk -ErrorAction SilentlyContinue
$Info = Get-Item $OutApk
$SizeMb = [math]::Round($Info.Length / 1MB, 2)
Write-Host ""
Write-Host "SUCCESS: $OutApk ($SizeMb MB)" -ForegroundColor Green
