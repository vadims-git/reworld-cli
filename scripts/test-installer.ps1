$ErrorActionPreference = 'Stop'
$root = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString())
$site = Join-Path $root 'site'
$env:RW_HOME = Join-Path $root 'home'
$env:RW_NO_PATH = '1'
$env:RW_ORIGIN = 'http://127.0.0.1:19891'
$exe = Join-Path $env:RW_HOME 'bin\rw.exe'
New-Item -ItemType Directory -Path "$site\releases" -Force | Out-Null
Copy-Item platform\public\releases\rw-windows-x86_64.exe,platform\public\releases\SHA256SUMS* -Destination "$site\releases"
$server = Start-Process python -ArgumentList '-m','http.server','19891','--bind','127.0.0.1' -WorkingDirectory $site -NoNewWindow -PassThru
try {
    Start-Sleep 2
    if ($server.HasExited) { throw 'Local test server failed' }
    & .\platform\public\releases\install.ps1
    & .\platform\public\releases\install.ps1
    if ((& $exe --version) -notlike 'rw Reworld *') { throw 'Missing executable' }
    $hash = (Get-FileHash $exe).Hash
    Set-Content -LiteralPath "$site\releases\rw-windows-x86_64.exe" -Value 'corrupt'
    try {
        & .\platform\public\releases\install.ps1
        throw 'Corrupt artifact accepted'
    } catch {
        if ($_.Exception.Message -ne 'Checksum mismatch.') { throw }
    }
    if ($hash -ne (Get-FileHash $exe).Hash) { throw 'Existing executable changed' }
} finally {
    if (!$server.HasExited) { Stop-Process -Id $server.Id -Force }
    # Windows holds the server's working directory open until termination completes.
    if (!$server.WaitForExit(10000)) { throw 'Local test server did not stop' }
    $server.Dispose()
    Remove-Item -Recurse -LiteralPath $root -Force
}
Write-Output 'PASS Windows installer'
