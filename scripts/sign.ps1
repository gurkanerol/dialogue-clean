# Dialogue Clean imzalama (kod imza sertifikasi gerekli)
# Kullanim: $env:SIGN_THUMBPRINT="..." ; .\scripts\sign.ps1
param([string]$Thumbprint = $env:SIGN_THUMBPRINT)
$ErrorActionPreference = 'Stop'
if (-not $Thumbprint) { throw "SIGN_THUMBPRINT ortam degiskenini ayarla (sertifika parmak izi)" }
$exe = "dist\dialogue-clean\dialogue-clean.exe"
$signtool = Get-Command signtool.exe -ErrorAction SilentlyContinue
if (-not $signtool) {
  $kits = "${env:ProgramFiles(x86)}\Windows Kits\10\bin"
  $cand = Get-ChildItem $kits -Recurse -Filter signtool.exe -ErrorAction SilentlyContinue | Where-Object { $_.FullName -match '\\x64\\signtool\.exe$' } | Sort-Object FullName -Descending | Select-Object -First 1
  if (-not $cand) { throw "signtool.exe bulunamadi (Windows SDK kurulu olmali)" }
  $signtoolExe = $cand.FullName
} else { $signtoolExe = $signtool.Source }
& $signtoolExe sign /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 /sha1 $Thumbprint $exe
if ($LASTEXITCODE -ne 0) { throw "imzalama basarisiz" }
Compress-Archive -Path $exe -DestinationPath 'dist\dialogue-clean-windows.zip' -CompressionLevel Optimal -Force
Write-Host "Imzalandi ve zip yenilendi: dist\dialogue-clean-windows.zip"
