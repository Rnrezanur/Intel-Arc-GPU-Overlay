# Intel PresentMon runtime

When the PresentMon service is missing, Arc Overlay offers to download Intel's official PresentMon 2.6.1 installer. It verifies the MSI's SHA-256 and Authenticode signature before launching Windows Installer. The MSI is downloaded at first run rather than embedded in Arc Overlay.

- Release: <https://github.com/GameTechDev/PresentMon/releases/tag/v2.6.1>
- Installer: `PresentMon-v2.6.1.msi`
- SHA-256: `8638d2331265f7e2637ff96e648bed2134cba79f80fa85e40d48371584c7ade6`
- Project license: MIT, see <https://github.com/GameTechDev/PresentMon/blob/main/LICENSE.txt>

The installer is approximately 170 MB and may install the PresentMon capture application as well as its shared Windows service. Only the service is needed by Arc Overlay; users do not need to launch the capture application. Windows requests administrator approval to install the system service.
