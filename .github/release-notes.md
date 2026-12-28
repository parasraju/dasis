Send files from Windows 11 to your iPhone over Wi-Fi.

**Download `dasis.exe` below** and open it on a Windows 11 x64 PC. No installer or Rust setup is required. The executable is unsigned.

1. Connect the PC and iPhone to the same trusted Wi-Fi network.
2. Drop files into Dasis and click **Start sharing**.
3. Scan the QR code with your iPhone Camera and download the files in Safari.
4. Click **Stop sharing** when finished. Anyone on the network with the link can download the selected files during the session.


To check the download in PowerShell, run `Get-FileHash .\dasis.exe -Algorithm SHA256` and compare the result with `SHA256SUMS.txt`.
