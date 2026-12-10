# Third-party sensor components

Arc Overlay embeds these unmodified, author-signed PawnIO modules as data:

- `AMDFamily17.bin` and its source `AMDFamily17.p`: AMD Ryzen Family 17h–1Ah SMN temperature access.
- `IntelMSR.bin` and its source `IntelMSR.p`: Intel MSR temperature access.

The PawnIO modules are by namazso and are licensed under LGPL-2.1-or-later. The accompanying `COPYING` file contains the license. Source: <https://github.com/namazso/PawnIO.Modules>, release 0.2.12. The module binaries are loaded and executed by PawnIO; Arc Overlay does not execute their contents itself.

`PawnIO_setup.exe` is the official, unmodified PawnIO 2.2.0 installer from <https://github.com/namazso/PawnIO.Setup/releases/tag/2.2.0>. Its SHA-256 is `1F519A22E47187F70A1379A48CA604981C4FCF694F4E65B734AAA74A9FBA3032`; its Authenticode signature was verified. The installer is extracted and launched only after the user accepts the app's install prompt. PawnIO is a signed kernel driver, so Windows requests administrator approval.

The AMD temperature register and conversion follow the public LibreHardwareMonitor AMD Family 17h implementation: <https://github.com/LibreHardwareMonitor/LibreHardwareMonitor/blob/master/LibreHardwareMonitorLib/Hardware/Cpu/Amd17Cpu.cs> (MPL-2.0). No LibreHardwareMonitor code is included.
