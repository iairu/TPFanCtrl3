# Undoes allow.sh.
rm -f /etc/modprobe.d/tpfanctrl3.conf /etc/udev/rules.d/90-tpfanctrl3.rules
udevadm control --reload
[ ! -e /proc/acpi/ibm/fan ] || { echo "level auto" > /proc/acpi/ibm/fan; chown 0 /proc/acpi/ibm/fan; }
exit 0
