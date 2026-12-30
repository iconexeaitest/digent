# Digent 2.1 for Windows

1. Download **Digent-2.1-x64.zip** (open it above, then choose Download raw file) and unzip it. It holds the installer, the user guide and the test report.
2. Open **Digent-2.1-setup-x64.exe**. The program is not signed, so Windows may show "Windows protected your PC". Choose More info, then Run anyway.
3. Open **Digent** from the desktop. The first page creates the admin.

It needs 64-bit Windows 10 or 11 and no administrator rights. Your data is kept in `%LOCALAPPDATA%\Digent` and stays when the program is updated or removed.

To check a download, run `Get-FileHash` with its name in PowerShell. It must show:

    0af62b5c12b746597d74f56012adba7e8314ccd38fd1395261f291011b40ae94  Digent-2.1-setup-x64.exe
    0b55b2c4605cfc127b7fb5c7e7f31a9098e20dc743e6acd76583a3bc387c79ea  Digent-2.1-x64.zip

Built from commit f06907bbb79c82e4c49b7b8931978235ac57021d
