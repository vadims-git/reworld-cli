& {
  $ErrorActionPreference = 'Stop'
  $origin = if ($env:RW_ORIGIN) { $env:RW_ORIGIN } else { '__RW_ORIGIN__' }
  if ($origin -notmatch '^https://[^/]+$|^http://(localhost|127\.0\.0\.1):[0-9]+$') { throw 'Use an HTTPS origin or loopback test server.' }
  if (-not [Environment]::Is64BitOperatingSystem) { throw '64-bit Windows required.' }
  $root = if ($env:RW_HOME) { $env:RW_HOME } else { Join-Path $HOME '.reworld' }
  $bin = Join-Path $root 'bin'
  $exe = Join-Path $bin 'rw.exe'
  $hashFile = Join-Path $root 'installed.sha256'
  $originFile = Join-Path $root 'origin'
  foreach ($path in @($root,$bin,$exe,$hashFile,$originFile)) {
    if ((Test-Path -LiteralPath $path) -and ((Get-Item -Force -LiteralPath $path).Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw 'Choose a directory without links.' }
  }
  if ((Test-Path -LiteralPath $exe) -and (!(Test-Path -LiteralPath $hashFile) -or ((Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash -ne (Get-Content -LiteralPath $hashFile -Raw).Trim()))) { throw 'Unmanaged or changed rw.exe left untouched.' }
  New-Item -ItemType Directory -Force -Path $bin | Out-Null
  $tmp = Join-Path $bin (([guid]::NewGuid().ToString()) + '.exe')
  try {
    $client = [Net.WebClient]::new()
    $rsa = [Security.Cryptography.RSA]::Create()
    try {
        $rsa.FromXmlString('__RW_PUBLIC_KEY__')
        $bytes = $client.DownloadData("$origin/releases/SHA256SUMS")
        $signature = $client.DownloadData("$origin/releases/SHA256SUMS.sig")
        if (!$rsa.VerifyData($bytes,$signature,[Security.Cryptography.HashAlgorithmName]::SHA256,[Security.Cryptography.RSASignaturePadding]::Pkcs1)) { throw 'Release signature verification failed.' }
        $manifest = [Text.Encoding]::UTF8.GetString($bytes)
    } finally { $client.Dispose(); $rsa.Dispose() }
    if ($manifest -notmatch '(?m)^([a-fA-F0-9]{64})\s+rw-windows-x86_64\.exe\s*$') { throw 'No Windows release.' }
    $expected = $Matches[1]
    Invoke-WebRequest -UseBasicParsing "$origin/releases/rw-windows-x86_64.exe" -OutFile $tmp
    if ((Get-FileHash -LiteralPath $tmp -Algorithm SHA256).Hash -ne $expected) { throw 'Checksum mismatch.' }
    if ((& $tmp --version) -notlike 'rw Reworld *') { throw 'Unexpected binary.' }
    Move-Item -LiteralPath $tmp -Destination $exe -Force
    [IO.File]::WriteAllText($hashFile,$expected)
    [IO.File]::WriteAllText($originFile,$origin)
    $userPath = [Environment]::GetEnvironmentVariable('Path','User')
    $collision = Get-Command rw -ErrorAction SilentlyContinue
    if ($collision -and $collision.Source -ne $exe) {
        Write-Output "Another command has this name. PATH unchanged. Use $exe"
    } elseif (!$env:RW_HOME -and $env:RW_NO_PATH -ne '1' -and ($userPath -split ';') -notcontains $bin) { [Environment]::SetEnvironmentVariable('Path',"$bin;$userPath",'User') }
    Write-Output "Installed $exe"
    & $exe capabilities
  } finally { Remove-Item -LiteralPath $tmp -Force -ErrorAction SilentlyContinue }
}
