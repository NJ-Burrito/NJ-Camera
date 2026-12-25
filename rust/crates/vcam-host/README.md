# vcam-host: installing and feeding "Open Camera"

The default camera is a DirectShow filter (`vcam-dshow`, 64 and 32 bit): one "Open Camera" entry that
any number of programs read at once, each in its own size and rate. It needs no service and no Windows 11.
Read on Windows 11 build 26300 by Chrome, Edge, Opera GX, ffmpeg and 32/64-bit test readers.

The Windows 11 (Media Foundation) camera is an opt-in (`Camera::set_windows_camera`, `vcam start`) for
programs that read Media Foundation or WinRT only, such as the Windows Camera app.

```
vcam filter install <vcam_dshow x64 dll> <x86 dll> [--trial] | filter uninstall --trial   (administrator)
vcam install | uninstall                                     (administrator; uninstall removes both)
vcam start [WxH@FPS ...] | stop                               (the Windows 11 cameras only)
vcam status | test-pattern [WxH@FPS ...] [--filter-only] [--fit fill|letterbox] [--seconds N]
```

Build: `cargo build --release -p vcam-dshow`, then the same with `--target i686-pc-windows-msvc`.
The second-process readers are `vcam-dshow --example read_ds` and `vcam-host --example read`.

`--trial` registers the filter as "Open Camera TEST" from `%ProgramFiles%\Open Camera\dshow-trial`.

## What it touches, and how to undo it by hand

`vcam uninstall` does all of this. By hand, in an administrator PowerShell, with camera apps closed:

```
.\vcam.exe stop                      # removes the device "Open Camera"
net stop FrameServerMonitor; net stop FrameServer   # they hold the DLL; they restart on demand
Remove-Item 'HKLM:\SOFTWARE\Classes\CLSID\{6F1D3C0A-8B52-4E0E-9A57-2C5B7A41D9E3}' -Recurse
Remove-Item "$env:ProgramFiles\Open Camera\vcam_source.dll"; Remove-Item "$env:ProgramFiles\Open Camera"
Remove-Item 'HKCU:\Software\Open Camera' -Recurse
```

The filter by hand, in an administrator PowerShell, with camera programs closed:

```
regsvr32 /u "$env:ProgramFiles\Open Camera\vcam_dshow64.dll"
C:\Windows\SysWOW64\regsvr32.exe /u "$env:ProgramFiles\Open Camera\vcam_dshow32.dll"
```
then delete the two DLLs through the Recycle Bin.

## Limits

- `install` and `uninstall` refuse while a program streams from any camera or has the filter loaded, and
  name it. `filter install` and `filter uninstall` refuse only while a program holds the files being
  replaced. Browsers and Discord load the filter just by listing cameras, so they must be closed.
- The filter offers NV12, I420 and YUY2, no RGB, and only shows frames from a feeder in the same Windows session.
- The listed sizes plus the size being fed; `set_fit` applies to all readers.
- Windows 11 camera: one ordinary app per entry, up to three entries; listed as "... (Windows Virtual Camera)".
- Not tried: Windows 10, Discord's or OBS's picture, a reboot, another user account as administrator.
