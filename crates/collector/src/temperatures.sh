# POSIX sh, shared by local Linux, SSH and BusyBox/OpenWrt.
# Use shell builtins for the per-core reads. Report one counter per package.
seen=" "
for counter in /sys/devices/system/cpu/cpu[0-9]*/thermal_throttle/package_throttle_count; do
  [ -r "$counter" ] || continue
  IFS= read -r pkg < "${counter%/thermal_throttle/*}/topology/physical_package_id" || continue
  case "$seen" in *" $pkg "*) continue ;; esac
  IFS= read -r count < "$counter" || continue
  printf 'count|%s|%s\n' "$pkg" "$count"
  seen="$seen$pkg "
done
for hw in /sys/class/hwmon/hwmon*; do
  [ -r "$hw/name" ] && IFS= read -r chip < "$hw/name" || continue
  case "$chip" in
    coretemp|k10temp|zenpower|nvme|pch_*|igb*|i350*|ixgbe*|mlx5*|mt76*|iwlwifi*|scpi_sensors|cpu_thermal|soc_thermal|acpitz) ;;
    *) continue ;;
  esac
  dev=$(readlink -f "$hw/device" 2>/dev/null)
  dev=${dev##*/}
  [ -n "$dev" ] && [ "$dev" != device ] || dev=$chip
  for t in "$hw"/temp*_input; do
    [ -r "$t" ] && IFS= read -r value < "$t" || continue
    base=${t%_input}
    label=${base##*/}
    crit=
    [ ! -r "${base}_label" ] || IFS= read -r label < "${base}_label"
    [ ! -r "${base}_crit" ] || IFS= read -r crit < "${base}_crit"
    printf '%s|%s|%s|%s|%s\n' "$chip" "$dev" "$label" "$value" "$crit"
  done
done
for zone in /sys/class/thermal/thermal_zone*; do
  [ -r "$zone/type" ] && IFS= read -r kind < "$zone/type" || continue
  case "$kind" in cpu-thermal|cpu_thermal|soc-thermal|soc_thermal|gpu-thermal|gpu_thermal|gpu-therm|GPU-therm)
    IFS= read -r value < "$zone/temp" && printf 'zone|%s|%s|%s|\n' "$kind" "$kind" "$value" ;;
  esac
done
true
