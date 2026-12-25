using namespace System.Windows.Automation
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Windows.Forms
$ErrorActionPreference='Stop'
if ($env:RUNNER_KIND -ne 'github-hosted') {throw 'Only run on a disposable GitHub runner'}
$exe=Join-Path $env:LOCALAPPDATA 'makerworkbox-scad/makerworkbox-scad-desktop.exe'
$homePath=Join-Path $env:RUNNER_TEMP 'upgrade-test'
New-Item -ItemType Directory -Path $homePath | Out-Null
$file=Join-Path $homePath 'test.scad'
Set-Content $file 'cube([17,11,5]);' -Encoding ascii
$env:MAKERWORKBOX_SCAD_HOME=Join-Path $env:RUNNER_TEMP 'scad-settings'
$env:WEBVIEW2_USER_DATA_FOLDER=Join-Path $env:RUNNER_TEMP 'scad-webview'
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS='--force-renderer-accessibility'
$app=Start-Process -FilePath $exe -ArgumentList ('"'+$file+'"') -PassThru
try {
  $deadline=(Get-Date).AddSeconds(20)
  do {
    Start-Sleep -Milliseconds 100
    $app.Refresh()
    if ($app.HasExited -or (Get-Date) -gt $deadline) {throw 'No application window'}
  } until ($app.MainWindowHandle -ne 0)
  $window=[AutomationElement]::FromHandle($app.MainWindowHandle)
  function Get-UiElements {
    $window.FindAll([TreeScope]::Descendants,[Condition]::TrueCondition)
  }
  function Wait-Control([string]$name, [switch]$Action) {
    $deadline=(Get-Date).AddSeconds(25)
    do {
      $control=Get-UiElements | Where-Object {
        if ($Action) {
          $_.Current.Name -eq $name -and $_.Current.ControlType.ProgrammaticName -in @('ControlType.Button','ControlType.MenuItem')
        } else {
          ([string]$_.Current.Name).StartsWith($name)
        }
      } | Select-Object -First 1
      if ($control) {Write-Host "Found $name"; return $control}
      Start-Sleep -Milliseconds 120
    } while ((Get-Date) -lt $deadline)
    throw "Missing $name"
  }
  function Invoke-Control([string]$name) {
    $control=Wait-Control $name -Action
    $control.SetFocus()
    Start-Sleep -Milliseconds 150
    [System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
  }
  function Open-Update {
    Invoke-Control 'File'
    Invoke-Control 'Check for updates'
  }
  Wait-Control "Version $env:TO is available" | Out-Null
  $editor=Wait-Control 'Source of test.scad'
  $editor.SetFocus()
  Start-Sleep -Milliseconds 300
  [System.Windows.Forms.SendKeys]::SendWait('^{END}// saved before upgrade')
  Start-Sleep -Milliseconds 400
  Open-Update
  Wait-Control 'Save or close all changed files' | Out-Null
  $editor.SetFocus()
  [System.Windows.Forms.SendKeys]::SendWait('^s')
  Start-Sleep -Milliseconds 800
  $saved=Get-Content $file -Raw
  if ($saved -notmatch 'saved before upgrade') {throw 'Failed to save before upgrade'}
  Open-Update
  Wait-Control "Update from $env:FROM to ${env:TO}?" | Out-Null
  Invoke-Control 'Download and install'
  Write-Host "Accepted signed update from $env:FROM to $env:TO"
  if (!$app.WaitForExit(120000)) {throw 'Update did not exit'}
  if ((Get-Content $file -Raw) -cne $saved) {throw 'Saved contents changed'}
  Write-Host 'Original process exited with saved contents intact'
} finally {
  if (!$app.HasExited) {$app.Kill()}
}
