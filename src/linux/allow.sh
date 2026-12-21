# Run once as root, through pkexec: lets the user with ID $1 control the fan, now and after every start.
set -e
uid=$1
fan=/proc/acpi/ibm/fan
modprobe -n thinkpad_acpi 2>/dev/null || exit 4
mkdir -p /etc/modprobe.d /etc/udev/rules.d
echo "options thinkpad_acpi fan_control=1" > /etc/modprobe.d/tpfanctrl3.conf
# The kernel driver registers its sensors last, so the fan file exists by then.
echo "ACTION==\"add\", SUBSYSTEM==\"hwmon\", ATTR{name}==\"thinkpad\", RUN+=\"$(command -v chown) $uid $fan\"" > /etc/udev/rules.d/90-tpfanctrl3.rules
udevadm control --reload || true
if ! grep -q "^commands:.*level" $fan 2>/dev/null; then
    # The option only counts when the driver is loaded.
    modprobe -r thinkpad_acpi 2>/dev/null || true
    modprobe thinkpad_acpi || exit 4
fi
[ -e $fan ] || exit 4
chown "$uid" $fan
grep -q "^commands:.*level" $fan || exit 3
