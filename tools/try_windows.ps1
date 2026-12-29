# Starts the app against tools/mock_funpay.py and checks what only Windows can show:
# installing, the tray service, the window, pasting, the encrypted key, notifications, memory
# use, updating and uninstalling. It changes the current user's setup, so it is meant for CI.
param([string]$Exe)
$ErrorActionPreference = 'Stop'
$Exe = (Resolve-Path $Exe).Path
New-Item -ItemType Directory -Force trial | Out-Null
$out = (Resolve-Path trial).Path
$env:FUNPAY_TRAY_BASE = 'http://127.0.0.1:8099'
$env:FUNPAY_TRAY_UPDATES = 'http://127.0.0.1:8099/updates'
$env:FUNPAY_TRAY_DIR = "$out\data"
New-Item -ItemType Directory -Force "$out\data\FunPayTray" | Out-Null
'{"hotkey": true}' | Set-Content "$out\data\FunPayTray\config.json"
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Namespace Native -Name Win -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool SetForegroundWindow(System.IntPtr h);
[DllImport("user32.dll")] public static extern System.IntPtr FindWindow(string cls, string title);
[DllImport("user32.dll")] public static extern bool PostMessage(System.IntPtr h, uint m, System.IntPtr w, System.IntPtr l);
[DllImport("user32.dll")] public static extern bool GetWindowRect(System.IntPtr h, out RECT r);
[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
[DllImport("user32.dll")] public static extern void keybd_event(byte k, byte scan, uint f, System.IntPtr e);
[DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, uint d, System.IntPtr e);
public struct RECT { public int Left, Top, Right, Bottom; }
'@
function Shot($name) {
    $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
    [System.Drawing.Graphics]::FromImage($bmp).CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
    $bmp.Save("$out\$name.png")
}
function Need($ok, $what) {
    if ($ok) { "ok    $what" } else { "FAIL  $what"; $script:bad = $true }
}
function Mock($path) { (Invoke-WebRequest "http://127.0.0.1:8099/mock/$path" -UseBasicParsing).Content }
function Running() { @(Get-CimInstance Win32_Process -Filter "Name='funpay-tray.exe'") }
function Windows() { , @(Running | Where-Object CommandLine -match '--ui' | ForEach-Object { Get-Process -Id $_.ProcessId }) }
function Service() { Running | Where-Object CommandLine -notmatch '--ui' | Select-Object -First 1 | ForEach-Object { Get-Process -Id $_.ProcessId } }
function Click($x, $y) {
    [Native.Win]::SetCursorPos($x, $y) | Out-Null
    [Native.Win]::mouse_event(2, 0, 0, 0, 0); [Native.Win]::mouse_event(4, 0, 0, 0, 0)
}
function Frame($p) {
    $r = New-Object Native.Win+RECT
    [Native.Win]::SetForegroundWindow($p.MainWindowHandle) | Out-Null
    [Native.Win]::GetWindowRect($p.MainWindowHandle, [ref]$r) | Out-Null
    $r
}
function Memory($p) { $p.Refresh(); '{0:n1} MB private, {1:n1} MB working set' -f ($p.PrivateMemorySize64 / 1MB), ($p.WorkingSet64 / 1MB) }

# GitHub's machines have no graphics card. Mesa draws in software, only for this trial.
$mesa = 'https://github.com/pal1000/mesa-dist-win/releases/download/24.2.7/mesa3d-24.2.7-release-msvc.7z'
Invoke-WebRequest $mesa -OutFile "$env:TEMP\mesa.7z"
$place = "$env:LOCALAPPDATA\Programs\FunPay Tray"
$installed = "$place\funpay-tray.exe"
$links = "$([Environment]::GetFolderPath('Programs'))\FunPay Tray.lnk", "$([Environment]::GetFolderPath('Desktop'))\FunPay Tray.lnk"
$entry = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\FunPayTray'
foreach ($dir in (Split-Path $Exe), $place) {
    7z e "$env:TEMP\mesa.7z" -o"$dir" 'x64\opengl32.dll' 'x64\libgallium_wgl.dll' 'x64\libglapi.dll' -y | Out-Null
}
$env:GALLIUM_DRIVER = 'llvmpipe'

# Clear the machine's own windows out of the pictures.
(New-Object -ComObject Shell.Application).MinimizeAll()
$mock = Start-Process python -ArgumentList 'tools/mock_funpay.py', '8099' -PassThru -WindowStyle Hidden
Start-Sleep 3
Start-Process $Exe
Start-Sleep 10
$service = Service
$window = Windows
Shot 'sign-in'
Need ($window.Count -eq 1) 'the window process starts'
Need ($service.Path -eq $installed) 'it installs itself and runs from there'
$shell = New-Object -ComObject WScript.Shell
foreach ($link in $links) { Need ((Test-Path $link) -and $shell.CreateShortcut($link).TargetPath -eq $installed) "shortcut: $link" }
Need ((Get-ItemProperty $entry).DisplayName -eq 'FunPay Tray') "it is in Windows' list of apps, version $((Get-ItemProperty $entry).DisplayVersion)"
$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
Need ((Get-ItemProperty $run).FunPayTray -eq "`"$installed`" --tray") 'it starts with Windows'
if ($window.Count -ne 1) { exit 1 }

# Sign in the way a person does: copy the key, press the Paste button, Enter.
Set-Clipboard 'golden_key=testkey1234;'
$r = Frame $window[0]
Click ($r.Left + 384) ($r.Top + 276)
Start-Sleep 1
Shot 'key-pasted'
[System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
Start-Sleep 7
Shot 'signed-in'
Need ((Mock 'log') -match 'POST runner') 'it signs in and polls'
$key = "$out\data\FunPayTray\session.dat"
Need ((Test-Path $key) -and -not ((Get-Content $key -Raw) -match 'testkey')) 'the key on disk is encrypted'
"      service: $(Memory $service)"
"      window:  $(Memory $window[0])"

$n = 1
foreach ($page in 'messages', 'sales', 'purchases', 'finances', 'reviews', 'offers', 'games', 'raise', 'themes', 'settings') {
    if ($page -eq 'reviews') { Mock 'log' | Out-Null }
    [System.Windows.Forms.SendKeys]::SendWait("^$($n % 10)"); Start-Sleep 3; Shot "$n-$page"
    if ($page -eq 'reviews') { Need ((Mock 'log') -match 'GET users/7') 'the reviews are loaded' }
    $n++
}
"      window after all pages: $(Memory $window[0])"

# Closing the window ends its process; the service stays and announces new messages.
$window[0].CloseMainWindow() | Out-Null
Start-Sleep 4
Need ((Windows).Count -eq 0) 'closing the window ends its process'
Need (-not $service.HasExited) 'the service keeps running'
Start-Sleep 3
"      service alone: $(Memory $service), $($service.Modules.Count) libraries"
"      graphics libraries in it: $(($service.Modules | Where-Object ModuleName -match 'opengl|gallium|glapi|glu32').ModuleName -join ', ')"
Mock 'incoming?chat=104&text=Hello%20from%20the%20trial' | Out-Null
Start-Sleep 8
Mock 'incoming?chat=101&text=%D0%9F%D1%80%D0%B8%D0%B2%D1%96%D1%82%20%D1%89%D0%B5%20%D1%80%D0%B0%D0%B7' | Out-Null
Start-Sleep 8
Shot 'notification'
Need (-not $service.HasExited) 'the service survives notifications'
# These machines are set to Do Not Disturb, so look in the notification center: Win+N.
foreach ($k in (0x5B, 0), (0x4E, 0), (0x4E, 2), (0x5B, 2)) { [Native.Win]::keybd_event($k[0], 0, $k[1], 0) }
Start-Sleep 3
Shot 'notification-center'
# Click the newest one: it should open that conversation.
Click 834 278
Start-Sleep 6
$window = Windows
Need ($window.Count -eq 1) 'clicking a notification opens the window'
if ($window.Count -eq 1) {
    # Ctrl+V into the message box of that conversation, then send.
    Set-Clipboard 'pasted with Ctrl+V'
    $r = Frame $window[0]
    Click ($r.Left + 395) ($r.Bottom - 36)
    Start-Sleep 1
    [System.Windows.Forms.SendKeys]::SendWait('^v'); Start-Sleep 1
    [System.Windows.Forms.SendKeys]::SendWait('{ENTER}'); Start-Sleep 3
    Shot 'message-pasted'
    Need ((Mock 'log') -match 'pasted with Ctrl\+V') 'pasting into a message and sending it'
    # And a screenshot from the clipboard.
    $picture = New-Object System.Drawing.Bitmap 300, 160
    [System.Drawing.Graphics]::FromImage($picture).Clear([System.Drawing.Color]::SteelBlue)
    [System.Windows.Forms.Clipboard]::SetImage($picture)
    [System.Windows.Forms.SendKeys]::SendWait('^v'); Start-Sleep 2
    Shot 'picture-pasted'
    [System.Windows.Forms.SendKeys]::SendWait('{ENTER}'); Start-Sleep 3
    Need ((Mock 'log') -match '"image": 777') 'pasting a screenshot and sending it'
    # A picture from the buyer opens inside the window.
    Mock 'picture?chat=101&w=800&h=500' | Out-Null
    Start-Sleep 8
    Click ($r.Left + 430) ($r.Bottom - 170)
    Start-Sleep 4
    Shot 'photo-opened'
    Need ((Mock 'log') -match 'GET pic/800x500.png') 'the picture is shown in the app'
    [System.Windows.Forms.SendKeys]::SendWait('{ESC}'); Start-Sleep 1
    $window[0].CloseMainWindow() | Out-Null; Start-Sleep 4
}

[System.Windows.Forms.SendKeys]::SendWait('^%f'); Start-Sleep 5
$window = Windows
Need ($window.Count -eq 1) 'Ctrl+Alt+F opens the window'
if ($window.Count -eq 1) { $window[0].CloseMainWindow() | Out-Null; Start-Sleep 4 }

# The desktop shortcut only brings the running copy forward.
Start-Process $links[1]
Start-Sleep 6
Need ((Service).Id -eq $service.Id -and (Running).Count -eq 2) 'the shortcut opens the window of the running copy'
Shot 'reopened'

# A different build replaces the installed one, even while it is running.
$update = "$(Split-Path $Exe)\update.exe"
Copy-Item $Exe $update
Add-Content $update -Value ([byte[]](0)) -AsByteStream
Start-Process $update
Start-Sleep 14
Shot 'updated'
Need ((Get-FileHash $installed).Hash -eq (Get-FileHash $update).Hash) 'a newer download updates the installed copy'
Need ((Service) -and (Service).Id -ne $service.Id -and (Windows).Count -eq 1) 'the updated copy is running'

# A new release installs itself while the window is closed, and only once.
(Windows)[0].CloseMainWindow() | Out-Null
Start-Sleep 4
$service = Service
$release = "$(Split-Path $Exe)\release.exe"
Copy-Item $Exe $release
Add-Content $release -Value ([byte[]](0, 0)) -AsByteStream
Mock "update?version=9.9.9&file=$([uri]::EscapeDataString($release))" | Out-Null
Start-Sleep 25
Need ((Get-FileHash $installed).Hash -eq (Get-FileHash $release).Hash) 'a new release installs itself'
$fresh = Service
Need ($fresh -and $fresh.Id -ne $service.Id -and (Windows).Count -eq 0) 'the new version runs in the tray'
Start-Sleep 12
Need ((Service).Id -eq $fresh.Id) 'the same release is not installed again and again'
Need ((Test-Path $key) -and (Mock 'log') -match 'POST runner') 'and the account is still signed in'

if (Test-Path "$out\data\FunPayTray\crash.log") { Get-Content "$out\data\FunPayTray\crash.log"; $bad = $true }
Get-WinEvent -FilterHashtable @{ LogName = 'Application'; ProviderName = 'Application Error' } -MaxEvents 5 -ErrorAction SilentlyContinue |
    Where-Object Message -match 'funpay' | ForEach-Object { $_.Message; $bad = $true }
Start-Process $installed '--uninstall', '--quiet'
Start-Sleep 10
Need (-not (Test-Path $installed) -and (Running).Count -eq 0) 'uninstalling removes the program'
Need (-not ($links | Where-Object { Test-Path $_ }) -and -not (Test-Path $entry)) 'and its shortcuts and list entry'
Need (-not (Get-ItemProperty $run).FunPayTray -and -not (Test-Path $key)) 'and the autostart entry and saved key'
Stop-Process $mock -Force
Get-Process funpay-tray -ErrorAction SilentlyContinue | Stop-Process -Force
Remove-Item "$out\data" -Recurse -Force -ErrorAction SilentlyContinue
if ($bad) { exit 1 }
