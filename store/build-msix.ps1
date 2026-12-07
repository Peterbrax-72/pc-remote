# Builds an UNSIGNED .msix for the Microsoft Store (Microsoft signs it when you submit).
# Run after:  npx tauri build --no-bundle
# Needs repository variables (copy exactly from Partner Center -> Product identity):
#   MSIX_IDENTITY_NAME, MSIX_PUBLISHER, MSIX_PUBLISHER_DISPLAY   (optional: MSIX_APP_DISPLAY_NAME)
param([string]$Version = "")
$ErrorActionPreference = "Stop"

function Fail($msg) { Write-Host "::error::$msg"; exit 1 }

$root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$conf = Get-Content (Join-Path $root "src-tauri/tauri.conf.json") -Raw | ConvertFrom-Json
if (-not $Version) { $Version = $conf.version }

# Store identity: read from store/identity.json (copy from Partner Center > Product identity).
# GitHub repository variables are NOT used any more, so nothing outside the repo can change these values.
$idFile = Join-Path $PSScriptRoot "identity.json"
if (-not (Test-Path $idFile)) { Fail "Missing $idFile" }
$idc = Get-Content $idFile -Raw | ConvertFrom-Json
# Partner Center shows values in braces or quotes: strip those and spaces.
function Clean($v) { if ($null -eq $v) { return "" }; return ($v.Trim().Trim('{', '}', '"', "'").Trim()) }
$identity  = Clean $idc.identityName
$publisher = Clean $idc.publisher
$pubDisp   = Clean $idc.publisherDisplayName
$display   = Clean $idc.appDisplayName

if ($identity -notmatch '^[-.A-Za-z0-9]+$') { Fail "Package identity name '$identity' has characters the Store does not allow (letters, digits, '-' and '.' only). Fix identityName in store/identity.json." }
if ($publisher -notmatch '^CN=') { Fail "Publisher '$publisher' must start with CN= (copy it from Partner Center > Product identity). Fix publisher in store/identity.json." }
Write-Host "Packaging as [$identity] / [$publisher] / [$pubDisp] / [$display]"

# 0.1.0 -> 0.1.0.0 (the Store needs 4 parts, and the last part must be 0)
$parts = @($Version.Split("-")[0].Split("."))
while ($parts.Count -lt 4) { $parts += "0" }
$msixVersion = ($parts[0..2] -join ".") + ".0"

$exe = Join-Path $root "target/release/pc-remote.exe"
if (-not (Test-Path $exe)) { Fail "Missing $exe. Run 'npx tauri build --no-bundle' first." }

$out = Join-Path $root "out"
$stage = Join-Path $out "msix-staging"
if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
New-Item -ItemType Directory -Force -Path (Join-Path $stage "Assets") | Out-Null
Copy-Item $exe $stage
Get-ChildItem (Split-Path $exe) -Filter "*.dll" -File -ErrorAction SilentlyContinue | Copy-Item -Destination $stage

foreach ($a in "Square44x44Logo.png", "Square150x150Logo.png", "StoreLogo.png") {
  $src = Join-Path $root "src-tauri/icons/$a"
  if (-not (Test-Path $src)) { Fail "Missing icon $src. Run 'npx tauri icon src-tauri/icons/icon.png'." }
  Copy-Item $src (Join-Path $stage "Assets/$a")
}

function X($s) { [System.Security.SecurityElement]::Escape($s) }
$manifest = Get-Content (Join-Path $PSScriptRoot "AppxManifest.xml.template") -Raw
$manifest = $manifest.Replace("{{IDENTITY_NAME}}", (X $identity))
$manifest = $manifest.Replace("{{PUBLISHER}}", (X $publisher))
$manifest = $manifest.Replace("{{PUBLISHER_DISPLAY}}", (X $pubDisp))
$manifest = $manifest.Replace("{{DISPLAY_NAME}}", (X $display))
$manifest = $manifest.Replace("{{VERSION}}", $msixVersion)
if ($manifest -match 'Name="\{') { Fail "Manifest still contains a brace in the identity name." }
[System.IO.File]::WriteAllText((Join-Path $stage "AppxManifest.xml"), $manifest, (New-Object System.Text.UTF8Encoding($false)))

$makeappx = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\makeappx.exe" -ErrorAction SilentlyContinue |
  Sort-Object FullName -Descending | Select-Object -First 1
if (-not $makeappx) { Fail "makeappx.exe not found (Windows 10/11 SDK is missing on this runner)." }

$msix = Join-Path $out "PC-Remote_${msixVersion}_x64.msix"
& $makeappx.FullName pack /d $stage /p $msix /o
if ($LASTEXITCODE -ne 0) { Fail "makeappx failed (exit $LASTEXITCODE)." }

Write-Host "Built $msix"
if ($env:GITHUB_STEP_SUMMARY) {
  $lines = @(
    "### MSIX built",
    "- File: $(Split-Path $msix -Leaf)",
    "- Version: $msixVersion",
    "- Upload it in Partner Center (unsigned is correct; Microsoft signs it)."
  )
  $lines | Out-File -FilePath $env:GITHUB_STEP_SUMMARY -Append -Encoding utf8
}
