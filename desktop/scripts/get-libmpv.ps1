# Puts libmpv, which plays video and sound, beside the built program. It is far too large for the
# repository. Run it again after `cargo clean`, and when another build is named here.
#
# It is our own build, with only what the app uses: https://github.com/opensome/libmpv. Try a new one in
# the app before naming it here, as docs/decisions.md says.
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

# installer/libmpv.txt names the build too.
$build = "build-11"
$hash = "1c7e4a6d0a3ea2e44a69e749408797147cfcdb032cf05d9990d28679a44b8fa0"
$url = "https://github.com/opensome/libmpv/releases/download/$build/libmpv.zip"

$target = Join-Path (Split-Path $PSScriptRoot) "target"
$folder = Join-Path $target "libmpv\$build"
$archive = Join-Path $folder "libmpv.zip"
$library = Join-Path $folder "libmpv-2.dll"

if (-not (Test-Path $library)) {
    New-Item -ItemType Directory -Force $folder | Out-Null
    Write-Output "Downloading $url"
    Invoke-WebRequest $url -OutFile $archive -UseBasicParsing
    if ((Get-FileHash $archive -Algorithm SHA256).Hash -ne $hash) {
        Remove-Item $archive
        throw "The download isn't the file it should be."
    }
    Expand-Archive $archive $folder -Force
    Remove-Item $archive
}
foreach ($profile in "debug", "release") {
    $place = Join-Path $target $profile
    New-Item -ItemType Directory -Force $place | Out-Null
    Copy-Item $library $place -Force
    Write-Output "Copied to $place"
}
