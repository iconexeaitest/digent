# Digent 2.0 for Windows

1. Download **Digent-2.0-x64.zip** (open it above, then choose Download raw file) and unzip it. It holds the installer, the user guide and the test report.
2. Open **Digent-2.0-setup-x64.exe**. The program is not signed, so Windows may show "Windows protected your PC". Choose More info, then Run anyway.
3. Open **Digent** from the desktop. The first page creates the admin.

It needs 64-bit Windows 10 or 11 and no administrator rights. Your data is kept in `%LOCALAPPDATA%\Digent` and stays when the program is updated or removed.

To check a download, run `Get-FileHash` with its name in PowerShell. It must show:

    508d83eeb1e5bdf6675a1d2ccc0013274a20ae319c5ce633d9c9c8485e7bd313  Digent-2.0-setup-x64.exe
    184f33c3a241df31ebd4d144685689214d6eb7dcf25696da9cc8608a06601475  Digent-2.0-x64.zip

Built from commit 35278c644c58b28d6349f7983dde96c87c031caa
