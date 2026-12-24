SunReactor for Windows (test package)
=====================================

Install
1. Unzip to a lasting folder (e.g. C:\Users\You\Apps\SunReactor), not Temp/Downloads.
2. Keep sunreactor-tray.exe, sunreactord.exe, and sunreactorctl.exe together.
3. Double-click sunreactor-tray.exe; it starts the background service itself.
   No Rust, terminal, or administrator rights are needed.

Windows SmartScreen notice
These test programs are not code-signed, so Windows may show "Windows protected
your PC" / "Unknown publisher". That only means Microsoft has not verified a
signing certificate for them; it is not a virus verdict and does not prove they
are safe. Decide whether you trust the GitHub repository you downloaded them
from; if you do, click "More info", then "Run anyway".

Using the icon
- Look behind the "^" arrow beside the clock; you can drag the icon onto the bar.
- Left-click opens or closes the brightness panel.
- Right-click opens Automatic, Pause for 1 hour, Open in Terminal, Copy report,
  Start at login, and Quit.

First run
- On first start, SunReactor creates config.toml and estimates your location
  from your Windows time zone until you pick a city.
- Default limits: laptop panel 15%-80%, external monitors 15%-50% (never off).

Sending a report
- Right-click the icon -> "Copy report" (works even when the service is stopped)
  or click "Copy report" in the panel, then paste into a GitHub issue.
- Home paths, user/computer names, coordinates, city, time zone, API keys, and
  serials are redacted first; still skim it before posting.

Removing SunReactor
1. Right-click the icon and untick "Start at login".
2. Right-click the icon and choose "Quit".
3. Delete the unzipped folder.
4. Delete both data folders (the second is inside the first):
   %LOCALAPPDATA%\SunReactor
   %LOCALAPPDATA%\SunReactor\state
