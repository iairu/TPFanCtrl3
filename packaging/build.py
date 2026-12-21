#!/usr/bin/env python3
"""Builds dist/TPFanCtrl3-<version>.zip containing the MSI.

    packaging/build.py --bump            next patch version, then build (use this for every release)
    packaging/build.py --bump minor      or: major
    packaging/build.py                   rebuild the current version

Runs on Linux with: rustup target i686-pc-windows-gnu, gcc-mingw-w64-i686, wixl, msitools, Python package olefile.
Windows Installer only upgrades in place when the version goes up, hence --bump.
"""
import os, re, subprocess, sys, zipfile

import msitables

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
os.chdir(ROOT)
TARGET = "i686-pc-windows-gnu"  # 32-bit: the legacy TVicPort.dll only loads into 32-bit programs
NAME = "TPFanCtrl3"
UPGRADE_CODE = "7C1D1D1E-6C0B-4C0E-9C57-3B7B0A5E33F3"  # identifies the product across versions: never change


def run(*cmd):
    print("+", " ".join(cmd), flush=True)
    subprocess.run(cmd, check=True)


def version(bump=None):
    text = open("Cargo.toml").read()
    v = [int(x) for x in re.search(r'^version = "(\d+)\.(\d+)\.(\d+)"', text, re.M).groups()]
    if bump:
        i = ["major", "minor", "patch"].index(bump)
        v = v[:i] + [v[i] + 1] + [0] * (2 - i)
        new = ".".join(map(str, v))
        open("Cargo.toml", "w").write(re.sub(r'^version = ".*"', f'version = "{new}"', text, count=1, flags=re.M))
    return ".".join(map(str, v))


# ---- wizard pages ------------------------------------------------------------------------------

class Dialog:
    """A 370x270 page. `dark` pages carry the full-size artwork, the others a banner with a title.

    Collects rows for the Windows Installer UI tables; wixl's own support for them is incomplete.
    """
    VISIBLE, ENABLED, SUNKEN, INDIRECT, CLEAR, SHIELD = 1, 2, 4, 8, 0x30000, 0x800000
    MODAL, MODELESS, ERROR, DISK_SPACE = 7, 5, 0x10007, 39  # Visible|Modal|Minimize, ...

    def __init__(self, id, title="", text="", dark=False, buttons="", kind=MODAL, size=(370, 270), first="Next"):
        self.id, self.size, self.kind = id, size, kind
        self.controls, self.events, self.conditions, self.mappings = [], [], [], []
        self.default = self.cancel = ""
        if size != (370, 270):
            return
        if dark:
            self.add("Bitmap", "Art", 0, 0, 370, 234, "Art_Dialog")
            self.add("Text", "Title", 135, 22, 225, 40, "{\\Dark_Big}" + title, attr=self.CLEAR)
            self.add("Text", "Body", 135, 70, 220, 150, "{\\Dark}" + text, attr=self.CLEAR)
        else:
            self.add("Bitmap", "Banner", 0, 0, 370, 44, "Art_Banner")
            self.add("Text", "Title", 15, 7, 300, 15, "{\\Dark_Title}" + title, attr=self.CLEAR)
            self.add("Text", "Subtitle", 15, 23, 300, 14, "{\\Dark}" + text, attr=self.CLEAR)
        self.add("Line", "Rule", 0, 234, 370, 0)
        self.button("Back", 180, "< &Back", enabled="Back" in buttons)
        self.button(first, 236, "&Next >" if first == "Next" else "&" + first, default=True, enabled=first in buttons)
        if first == "Install":
            self.controls[-1][6] |= self.SHIELD
        self.button("Cancel", 304, "Cancel", cancel="Cancel" in buttons, enabled="Cancel" in buttons)
        self.cancel = self.cancel or first  # Esc closes the last page

    def add(self, type, id, x, y, w, h, text="", prop="", attr=0, events=(), subscribe=None):
        self.controls.append([id, type, x, y, w, h, attr | self.VISIBLE | self.ENABLED, prop, text])
        if subscribe:
            self.mappings.append((id, *subscribe))
        return self.on(id, *events)

    def button(self, id, x, text, y=243, w=56, h=17, default=False, cancel=False, enabled=True, events=()):
        self.add("PushButton", id, x, y, w, h, text, events=events)
        if not enabled:
            self.controls[-1][6] &= ~self.ENABLED
        self.default = id if default else self.default
        self.cancel = id if cancel else self.cancel
        return self

    def on(self, control, *events):
        """events: (event, value[, condition]); an event of the form [PROPERTY] sets a property."""
        self.events += [(control, e[0], e[1], e[2] if len(e) > 2 else "1", i + 1) for i, e in enumerate(events)]
        return self

    def rows(self):
        # Tab order: the page's own controls top to bottom, then the buttons; it starts at the default button.
        bottom = [c for c in self.controls if c[1] == "PushButton" and c[3] == 243]
        chain = [c[0] for c in self.controls if c not in bottom and c[1] not in ("Bitmap", "Line", "ProgressBar")
                 and (c[1] != "Text" or "&" in c[8])]
        chain += [c[0] for c in sorted(bottom, key=lambda c: c[0] != self.default)]
        follow = dict(zip(chain, chain[1:] + chain[:1])) if self.kind != self.ERROR else {}
        first = "ErrorText" if self.kind == self.ERROR else self.default or chain[0]
        return {
            "Dialog": [(self.id, 50, 50, *self.size, self.kind, "[ProductName] Setup", first, self.default, self.cancel)],
            "Control": [(self.id, *c, follow.get(c[0], ""), "") for c in self.controls],
            "ControlEvent": [(self.id, *e) for e in self.events],
            "ControlCondition": [(self.id, *c) for c in self.conditions],
            "EventMapping": [(self.id, *m) for m in self.mappings],
            "CheckBox": [(c[7], "1") for c in self.controls if c[1] == "CheckBox"],
        }


SCHEMA = {  # columns, types, number of key columns
    "Dialog": ("Dialog HCentering VCentering Width Height Attributes Title Control_First Control_Default Control_Cancel", "s72 i2 i2 i2 i2 I4 L128 s50 S50 S50", 1),
    "Control": ("Dialog_ Control Type X Y Width Height Attributes Property Text Control_Next Help", "s72 s50 s20 i2 i2 i2 i2 I4 S72 L0 S50 L50", 2),
    "ControlEvent": ("Dialog_ Control_ Event Argument Condition Ordering", "s72 s50 s50 s255 S255 I2", 5),
    "ControlCondition": ("Dialog_ Control_ Action Condition", "s72 s50 s50 s255", 4),
    "EventMapping": ("Dialog_ Control_ Event Attribute", "s72 s50 s50 s50", 3),
    "CheckBox": ("Property Value", "s72 S64", 1),
    "RadioButton": ("Property Order Value X Y Width Height Text Help", "s72 i2 s64 i2 i2 i2 i2 L0 L50", 2),
    "ListBox": ("Property Order Value Text", "s72 i2 s64 L64", 2),
    "ComboBox": ("Property Order Value Text", "s72 i2 s64 L64", 2),
    "ListView": ("Property Order Value Text Binary_", "s72 i2 s64 L64 S72", 2),
    "TextStyle": ("TextStyle FaceName Size Color StyleBits", "s72 s32 i2 I4 I2", 1),
    "Upgrade": ("UpgradeCode VersionMin VersionMax Language Attributes Remove ActionProperty", "s38 S20 S20 S255 i4 S255 s72", 5),
    "UIText": ("Key Text", "s72 L255", 1),
}


def ui_tables():
    grey = lambda v: v | v << 8 | v << 16
    t = {
        "RadioButton": [("LAYOUT", 1, "pro", 0, 0, 150, 14, "&Professional (one page)", ""),
                        ("LAYOUT", 2, "basic", 170, 0, 150, 14, "B&asic (several pages)", "")],
        "TextStyle": [("Normal", "Segoe UI", 8, "", ""), ("Dark", "Segoe UI", 8, grey(200), ""),
                      ("Dark_Title", "Segoe UI", 10, grey(230), 1), ("Dark_Big", "Segoe UI", 14, grey(230), "")],
        "ListBox": [], "ComboBox": [], "ListView": [],  # empty, but expected to exist
        "UIText": [("AbsentPath", ""), ("bytes", "bytes"), ("KB", "KB"), ("MB", "MB"), ("GB", "GB"), ("NewFolder", "New folder|New folder")],
    }
    for d in dialogs():
        for name, rows in d.rows().items():
            t.setdefault(name, []).extend(rows)
    return t


x = lambda s: s.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")
CANCEL = ("SpawnDialog", "CancelDlg")
go = lambda d: ("NewDialog", d)


def dialogs():
    d = []
    page = lambda *a, **k: d.append(Dialog(*a, **k)) or d[-1]
    SUNKEN, INDIRECT = Dialog.SUNKEN, Dialog.INDIRECT

    page("WelcomeDlg", "Welcome to [ProductName] [ProductVersion]", dark=True, buttons="Next Cancel",
         text="This wizard installs [ProductName] on your computer.\r\n\r\nAn older version is replaced; your profiles and settings are kept."
              "\r\n\r\nClick Next to continue.").on("Next", go("LicenseDlg")).on("Cancel", CANCEL)

    p = page("LicenseDlg", "Licence and safety notice", "Please read this before you continue.", buttons="Back Next Cancel") \
        .add("ScrollableText", "Notice", 20, 56, 330, 142, rtf(), attr=SUNKEN) \
        .add("CheckBox", "Accept", 20, 207, 330, 16, "I &understand and accept", "ACCEPTED") \
        .on("Back", go("WelcomeDlg")).on("Next", (*go("FolderDlg"), "ACCEPTED")).on("Cancel", CANCEL)
    p.conditions += [("Next", "Disable", "NOT ACCEPTED"), ("Next", "Enable", "ACCEPTED")]

    page("FolderDlg", "Destination folder", "Choose where [ProductName] is installed.", buttons="Back Next Cancel") \
        .add("Text", "Label", 20, 64, 330, 12, "Install [ProductName] &to:") \
        .add("PathEdit", "Folder", 20, 78, 262, 18, "", "INSTALLDIR", SUNKEN) \
        .button("Browse", 288, "B&rowse...", 78, 62, 18, events=[("[_BrowseProperty]", "INSTALLDIR"), ("SpawnDialog", "BrowseDlg")]) \
        .add("Text", "Note", 20, 108, 330, 24, "Settings and logs are stored separately in ProgramData and survive updates and removal.") \
        .on("Back", go("LicenseDlg")).on("Next", ("SetTargetPath", "INSTALLDIR"), go("OptionsDlg")).on("Cancel", CANCEL)

    page("OptionsDlg", "Options", "All of these can be changed later.", buttons="Back Next Cancel") \
        .add("RadioButtonGroup", "Layout", 20, 52, 330, 16, "", "LAYOUT") \
        .add("Bitmap", "PicPro", 20, 70, 132, 78, "Art_Pro") \
        .add("Bitmap", "PicBasic", 190, 70, 132, 78, "Art_Basic") \
        .add("Text", "HintPro", 20, 152, 150, 20, "Everything on a single dense page.") \
        .add("Text", "HintBasic", 190, 152, 160, 20, "Larger controls on several pages.") \
        .add("CheckBox", "Startup", 20, 184, 330, 14, "&Launch at startup (recommended, starts in the tray)", "STARTUP") \
        .add("CheckBox", "Desktop", 20, 204, 330, 14, "Create a &desktop shortcut", "DESKTOPSHORTCUT") \
        .on("Back", go("FolderDlg")).on("Next", go("ReadyDlg")).on("Cancel", CANCEL)

    page("ReadyDlg", "Ready to install", "Setup has everything it needs.", buttons="Back Install Cancel", first="Install", kind=Dialog.DISK_SPACE) \
        .add("Text", "Body", 20, 64, 330, 20, "Click Install to begin, or Back to review your choices.") \
        .add("Text", "Where", 20, 92, 330, 40, "Destination folder:\r\n[INSTALLDIR]") \
        .on("Back", go("OptionsDlg")).on("Cancel", CANCEL) \
        .on("Install", ("EndDialog", "Return", "OutOfDiskSpace <> 1"), ("SpawnDialog", "DiskDlg", "OutOfDiskSpace = 1"))

    page("MaintenanceDlg", "[ProductName] is already installed", dark=True, buttons="Cancel",
         text="Repair restores missing or damaged files.\r\n\r\nRemove uninstalls the program. Your profiles stay in ProgramData.") \
        .button("Repair", 135, "&Repair", 160, 90, 20, default=True,
                events=[("ReinstallMode", "omus"), ("Reinstall", "ALL"), ("EndDialog", "Return")]) \
        .button("Remove", 235, "Re&move", 160, 90, 20, events=[("Remove", "ALL"), ("EndDialog", "Return")]) \
        .on("Cancel", CANCEL)

    page("ProgressDlg", "Please wait", "Setup is working. This takes only a few seconds.", buttons="Cancel", kind=Dialog.MODELESS) \
        .add("Text", "Action", 20, 100, 330, 12, subscribe=("ActionText", "Text")) \
        .add("ProgressBar", "Bar", 20, 116, 330, 10, "Progress", attr=0x10000, subscribe=("SetProgress", "Progress")) \
        .on("Cancel", CANCEL)

    p = page("FinishDlg", "Setup is complete", dark=True, buttons="Finish", first="Finish",
             text="Click Finish to close the wizard.\r\n\r\nTo reach the fan controller, [ProductName] uses the free, signed PawnIO driver. "
                  "If you do not have it yet, the program shows a button that takes you to its download.") \
        .add("CheckBox", "Launch", 12, 245, 160, 14, "&Launch [ProductName] now", "LAUNCHAPP") \
        .on("Finish", ("DoAction", "LaunchApp", 'LAUNCHAPP = "1" AND NOT Installed'), ("EndDialog", "Return"))
    p.conditions.append(("Launch", "Hide", "Installed"))

    for id, title, text in [
        ("CancelledDlg", "Setup was cancelled", "Nothing was changed on your computer."),
        ("FailedDlg", "Setup did not finish", "An error stopped the installation and all changes were undone.\r\n\r\nPlease run the installer again."),
    ]:
        page(id, title, text, dark=True, buttons="Finish", first="Finish").on("Finish", ("EndDialog", "Exit"))

    # Small boxes.
    page("CancelDlg", size=(260, 85)).add("Text", "Text", 20, 18, 220, 24, "Do you want to cancel the installation of [ProductName]?") \
        .button("Yes", 72, "&Yes", 57, events=[("EndDialog", "Exit")]) \
        .button("No", 132, "&No", 57, default=True, cancel=True, events=[("EndDialog", "Return")])
    page("DiskDlg", size=(260, 85)).add("Text", "Text", 20, 18, 220, 30, "There is not enough free space on the selected drive. Please choose another folder.") \
        .button("OK", 102, "OK", 57, default=True, cancel=True, events=[("EndDialog", "Return")])
    page("BrowseDlg", size=(300, 220)) \
        .add("Text", "Label", 15, 12, 200, 10, "&Look in:") \
        .add("DirectoryCombo", "Combo", 15, 24, 215, 80, "", "_BrowseProperty", INDIRECT | 0x60000) \
        .button("Up", 235, "Up", 23, 24, 16, events=[("DirectoryListUp", "0")]) \
        .button("New", 261, "New", 23, 28, 16, events=[("DirectoryListNew", "0")]) \
        .add("DirectoryList", "List", 15, 44, 274, 110, "", "_BrowseProperty", INDIRECT | SUNKEN) \
        .add("PathEdit", "Path", 15, 162, 274, 18, "", "_BrowseProperty", INDIRECT | SUNKEN) \
        .button("OK", 172, "OK", 192, default=True, events=[("SetTargetPath", "[_BrowseProperty]"), ("EndDialog", "Return")]) \
        .button("Cancel", 233, "Cancel", 192, cancel=True, events=[("Reset", "0"), ("EndDialog", "Return")])
    # Windows Installer prescribes these control names and lines the buttons up itself.
    p = page("ErrorDlg", size=(270, 105), kind=Dialog.ERROR).add("Text", "ErrorText", 20, 15, 230, 55, "Information text", attr=0x20000)
    for t in ["Abort", "Cancel", "Ignore", "No", "OK", "Retry", "Yes"]:
        p.button(t[0], 100, t, 80, events=[("EndDialog", "Error" + t.capitalize())])
    return d


NOTICE = [
    ("b", "Public domain"),
    ("", "This is free and unencumbered software released into the public domain (Unlicense). Anyone may copy, modify, publish, use, sell or distribute it, for any purpose and by any means. "
         "The software is provided \"as is\", without warranty of any kind, express or implied. In no event shall the authors be liable for any claim, damages or other liability arising from the software or its use."),
    ("b", "Safety"),
    ("", "TPFanCtrl3 takes over the cooling fan from the computer's firmware. A profile that is too quiet for your workload lets components run hot, which can cause throttling, shutdowns or a shorter service life. "
         "The program returns control to the firmware when it exits, when the computer sleeps, when readings fail, and above a critical temperature. It cannot do so if it is terminated by force."),
    ("b", "Hardware"),
    ("", "Fan control works only on supported business laptops. On any other machine the program only monitors. Administrator rights are required."),
    ("b", "Third-party components"),
    ("", "The PawnIO module LpcACPIEC.bin is included under the GNU LGPL 2.1. See THIRD-PARTY.txt in the installation folder."),
]


def rtf():
    out = r"{\rtf1\ansi\deff0{\fonttbl{\f0 Segoe UI;}}\fs18 "
    for style, t in NOTICE:
        out += (r"{\b " + t + r"}\par " if style else t + r"\par\par ")
    return out + "}"


# ---- package -----------------------------------------------------------------------------------

def wxs(v, exe):
    keep = lambda prop, value, cond, id: (id, prop, value, cond)
    sets = [  # Previous choices become the defaults. Order matters.
        keep("INSTALLDIR", "[PREV_DIR]", "PREV_DIR AND NOT INSTALLDIR", "KeepDir"),
        keep("LAYOUT", "[PREV_LAYOUT]", 'NOT LAYOUT AND (PREV_LAYOUT = "pro" OR PREV_LAYOUT = "basic")', "KeepLayout"),
        keep("LAYOUT", "pro", "NOT LAYOUT", "DefaultLayout"),
        keep("STARTUP", "1", 'NOT STARTUP AND PREV_STARTUP <> "0"', "KeepStartup"),
        keep("DESKTOPSHORTCUT", "1", 'NOT DESKTOPSHORTCUT AND PREV_DESKTOP = "1"', "KeepDesktop"),
    ]
    actions = "".join(f'<CustomAction Id="{i}" Property="{p}" Value="{val}" Execute="firstSequence"/>\n' for i, p, val, _ in sets)
    order = ""
    for n, (i, _, _, cond) in enumerate(sets):  # right after AppSearch (50), before costing
        order += f'<Custom Action="{i}" Sequence="{51 + n}">{x(cond)}</Custom>\n'
    search = lambda p, n: f'<Property Id="{p}"><RegistrySearch Id="S{p}" Root="HKLM" Key="Software\\{NAME}" Name="{n}" Type="raw"/></Property>\n'
    return f'''<?xml version="1.0" encoding="utf-8"?>
<Wix xmlns="http://schemas.microsoft.com/wix/2006/wi">
<Product Id="*" Name="{NAME}" Language="1033" Version="{v}" Manufacturer="{NAME}" UpgradeCode="{UPGRADE_CODE}">
<Package InstallerVersion="500" Compressed="yes" InstallScope="perMachine" Description="{NAME} {v}" Comments="Fan control for business laptops" Manufacturer="{NAME}"/>
<MajorUpgrade DowngradeErrorMessage="A newer version of {NAME} is already installed."/>
<Media Id="1" Cabinet="app.cab" EmbedCab="yes"/>
<Icon Id="App.ico" SourceFile="assets/app.ico"/>
<Property Id="ARPPRODUCTICON" Value="App.ico"/>
<Property Id="ARPNOMODIFY" Value="1"/>
<Property Id="ARPCOMMENTS" Value="Fan control for business laptops"/>
<!-- The program quits by itself when asked (see QuitApp), so no "files in use" prompt is needed. -->
<Property Id="MSIRESTARTMANAGERCONTROL" Value="Disable"/>
<Property Id="LAUNCHAPP" Value="1"/>
<Property Id="STARTUPVALUE" Value="0"/>
<Property Id="DESKTOPVALUE" Value="0"/>
{search("PREV_DIR", "InstallDir")}{search("PREV_LAYOUT", "Layout")}{search("PREV_STARTUP", "Startup")}{search("PREV_DESKTOP", "Desktop")}
<Directory Id="TARGETDIR" Name="SourceDir">
  <Directory Id="ProgramFilesFolder"><Directory Id="INSTALLDIR" Name="{NAME}">
    <Component Id="Program" Guid="0E2A5B7C-61E5-4B26-8E0E-6E5C2C6A1B01">
      <File Id="MainExe" Source="{exe}" Name="{NAME}.exe" KeyPath="yes"/>
      <File Id="EcModule" Source="packaging/driver/LpcACPIEC.bin"/>
      <File Id="License" Source="LICENSE" Name="LICENSE.txt"/>
      <File Id="ThirdParty" Source="packaging/THIRD-PARTY.txt"/>
      <File Id="Lgpl" Source="packaging/driver/COPYING" Name="LGPL-2.1.txt"/>
    </Component>
    <Component Id="Settings" Guid="0E2A5B7C-61E5-4B26-8E0E-6E5C2C6A1B02">
      <RegistryValue Root="HKLM" Key="Software\\{NAME}" Name="InstallDir" Type="string" Value="[INSTALLDIR]" KeyPath="yes"/>
      <RegistryValue Root="HKLM" Key="Software\\{NAME}" Name="Layout" Type="string" Value="[LAYOUT]"/>
      <RegistryValue Root="HKLM" Key="Software\\{NAME}" Name="Startup" Type="string" Value="[STARTUPVALUE]"/>
      <RegistryValue Root="HKLM" Key="Software\\{NAME}" Name="Desktop" Type="string" Value="[DESKTOPVALUE]"/>
    </Component>
  </Directory></Directory>
  <Directory Id="ProgramMenuFolder">
    <Component Id="StartMenu" Guid="0E2A5B7C-61E5-4B26-8E0E-6E5C2C6A1B03">
      <Shortcut Id="StartShortcut" Name="{NAME}" Target="[INSTALLDIR]{NAME}.exe" Icon="App.ico" WorkingDirectory="INSTALLDIR"/>
      <RegistryValue Root="HKLM" Key="Software\\{NAME}" Name="StartMenu" Type="string" Value="1" KeyPath="yes"/>
    </Component>
  </Directory>
  <Directory Id="DesktopFolder">
    <Component Id="Desktop" Guid="0E2A5B7C-61E5-4B26-8E0E-6E5C2C6A1B04">
      <Shortcut Id="DesktopShortcut" Name="{NAME}" Target="[INSTALLDIR]{NAME}.exe" Icon="App.ico" WorkingDirectory="INSTALLDIR"/>
      <RegistryValue Root="HKLM" Key="Software\\{NAME}" Name="DesktopLink" Type="string" Value="1" KeyPath="yes"/>
    </Component>
  </Directory>
</Directory>
<Feature Id="Main" Title="{NAME}" Level="1">
  <ComponentRef Id="Program"/><ComponentRef Id="Settings"/><ComponentRef Id="StartMenu"/><ComponentRef Id="Desktop"/>
</Feature>

{actions}
<CustomAction Id="StartupOn" Property="STARTUPVALUE" Value="1"/>
<CustomAction Id="DesktopOn" Property="DESKTOPVALUE" Value="1"/>
<!-- Maintenance switches of the program itself. They run elevated and never fail the installation. -->
<CustomAction Id="QuitApp" FileKey="MainExe" ExeCommand="--quit" Execute="deferred" Impersonate="no" Return="ignore"/>
<CustomAction Id="RemoveStartup" FileKey="MainExe" ExeCommand="--remove-startup" Execute="deferred" Impersonate="no" Return="ignore"/>
<CustomAction Id="InstallStartup" FileKey="MainExe" ExeCommand="--install-startup [UserSID]" Execute="deferred" Impersonate="no" Return="ignore"/>
<!-- Through Explorer: the wizard is not elevated and cannot start an elevated program directly. -->
<CustomAction Id="LaunchApp" FileKey="MainExe" ExeCommand="&quot;[WindowsFolder]explorer.exe&quot; &quot;[INSTALLDIR]{NAME}.exe&quot;" Return="asyncNoWait"/>

<InstallUISequence>
{order}
  <Show Dialog="WelcomeDlg" After="CostFinalize">NOT Installed</Show>
  <Show Dialog="MaintenanceDlg" After="WelcomeDlg">Installed</Show>
  <Show Dialog="ProgressDlg" After="MaintenanceDlg">1</Show>
  <Show Dialog="FinishDlg" OnExit="success"/>
  <Show Dialog="CancelledDlg" OnExit="cancel"/>
  <Show Dialog="FailedDlg" OnExit="error"/>
</InstallUISequence>
<InstallExecuteSequence>
{order}
  <Custom Action="StartupOn" Sequence="1001">STARTUP = "1"</Custom>
  <Custom Action="DesktopOn" Sequence="1002">DESKTOPSHORTCUT = "1"</Custom>
  <Custom Action="QuitApp" After="InstallInitialize">Installed</Custom>
  <Custom Action="RemoveStartup" After="QuitApp">REMOVE = "ALL"</Custom>
  <Custom Action="InstallStartup" Sequence="6500">STARTUP = "1" AND NOT REMOVE</Custom>
</InstallExecuteSequence>

<Property Id="DefaultUIFont" Value="Normal"/>
<Property Id="ErrorDialog" Value="ErrorDlg"/>
<Binary Id="Art_Dialog" SourceFile="packaging/art/dialog.bmp"/>
<Binary Id="Art_Banner" SourceFile="packaging/art/banner.bmp"/>
<Binary Id="Art_Pro" SourceFile="packaging/art/layout-pro.bmp"/>
<Binary Id="Art_Basic" SourceFile="packaging/art/layout-basic.bmp"/>
</Product>
</Wix>
'''


def main():
    args = sys.argv[1:]
    bump = None
    if "--bump" in args:
        rest = args[args.index("--bump") + 1:]
        bump = rest[0] if rest else "patch"
    v = version(bump)
    run("cargo", "test", "--quiet")
    run("cargo", "build", "--release", "--target", TARGET)
    os.makedirs("target/msi", exist_ok=True)
    os.makedirs("dist", exist_ok=True)
    open("target/msi/app.wxs", "w").write(wxs(v, f"target/{TARGET}/release/{NAME}.exe"))
    msi = f"dist/{NAME}-{v}.msi"
    run("wixl", "-o", msi, "target/msi/app.wxs")
    finish(msi, v)
    with zipfile.ZipFile(f"dist/{NAME}-{v}.zip", "w", zipfile.ZIP_DEFLATED) as z:
        z.write(msi, os.path.basename(msi))
    print(f"dist/{NAME}-{v}.zip")


def finish(msi, v):
    """What wixl cannot express is written into the database directly, then checked."""
    secure = "WIX_DOWNGRADE_DETECTED;WIX_UPGRADE_DETECTED;INSTALLDIR;LAYOUT;STARTUP;DESKTOPSHORTCUT;PREV_DIR;PREV_LAYOUT;PREV_STARTUP;PREV_DESKTOP"
    queries = [
        "UPDATE `Component` SET `Condition` = 'DESKTOPSHORTCUT = \"1\"' WHERE `Component` = 'Desktop'",
        # Without a version here, an upgrade would judge the installed program to be newer and lose it.
        f"UPDATE `File` SET `Version` = '{v}.0', `Language` = '1033' WHERE `File` = 'MainExe'",
        # Handed over from the wizard to the elevated part of the installation.
        f"UPDATE `Property` SET `Value` = '{secure}' WHERE `Property` = 'SecureCustomProperties'",
        # 34: command line with a working directory, + 192: do not wait for it
        "UPDATE `CustomAction` SET `Type` = 226, `Source` = 'INSTALLDIR' WHERE `Action` = 'LaunchApp'",
    ]
    tables = ui_tables()
    # 1 + 512: a rebuild of the same version replaces the installed one too, instead of sitting beside it.
    code = "{" + UPGRADE_CODE + "}"
    tables["Upgrade"] = [(code, "", v, "", 513, "", "WIX_UPGRADE_DETECTED"), (code, v, "", "", 2, "", "WIX_DOWNGRADE_DETECTED")]
    for name, rows in tables.items():
        columns, types, keys = SCHEMA[name]
        columns = columns.split()
        # In this format \x11 and \x19 stand for carriage return and line feed.
        cell = lambda v: str(v).replace("\r", "\x11").replace("\n", "\x19")
        lines = ["\t".join(columns), "\t".join(types.split()), "\t".join([name] + columns[:keys])]
        lines += ["\t".join(map(cell, r)) for r in rows]
        with open(f"target/msi/{name}.idt", "w", newline="") as f:
            f.write("\r\n".join(lines) + "\r\n")
        run("msibuild", msi, "-i", f"target/msi/{name}.idt")
    for q in queries:
        run("msibuild", msi, "-q", q)
    msitables.finish(msi)


if __name__ == "__main__":
    main()
