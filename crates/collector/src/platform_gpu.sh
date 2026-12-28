# POSIX sh. Candidates can be reached through several symlinks. Only send
# kernel identifiers to the Rust classifier, never use cardN as an identity.
gpu_seen=" "
gpu_read() {
  value=
  [ ! -r "$1" ] || IFS= read -r value < "$1" || :
}
gpu_field() {
  gpu_read "$2"
  case "$value" in ''|*'|'*) return ;; esac
  printf '|%s=%s' "$1" "$value"
}

gpu_sample() {
  dev=$1
  id=${dev##*/}
  case "$id" in ''|*[!a-zA-Z0-9:._-]*) return ;; esac
  case "$gpu_seen" in *" $id "*) return ;; esac
  [ -r "$dev/uevent" ] || return
  driver= dt= pci= class=
  while IFS='=' read -r key value || [ -n "$key" ]; do
    case "$key" in
      DRIVER) driver=$value ;;
      OF_COMPATIBLE_[0-9]*) dt="${dt:+$dt }$value" ;;
      PCI_ID) pci=$value ;;
      PCI_CLASS) class=$value ;;
    esac
  done < "$dev/uevent"
  if [ -z "$driver" ] && [ -L "$dev/driver" ]; then
    driver=$(readlink "$dev/driver" 2>/dev/null)
    driver=${driver##*/}
  fi
  if [ -n "$pci$class" ]; then
    # Leave NVIDIA's proprietary driver to NVML, even on mixed hosts.
    case "$class:$driver" in
      3????:amdgpu|3????:radeon|3????:i915|3????:xe|3????:nouveau) ;;
      *) return ;;
    esac
  else
    if [ -z "$dt" ] && [ -r "$dev/of_node/compatible" ]; then
      dt=$(tr '\000' ' ' < "$dev/of_node/compatible" 2>/dev/null)
    fi
    # Ignore unrelated devfreq domains (memory, interconnect, NPU, ...).
    case "$driver $dt" in
      *mali*|*lima*|*panfrost*|*panthor*|*adreno*|*kgsl*|*v3d*|*nvgpu*|*nvidia,*|*powervr*|*pvr*|*img,*|*th1520-gpu*|*vivante*|*etnaviv*) ;;
      *) return ;;
    esac
  fi
  gpu_seen="$gpu_seen$id "
  printf 'sysgpu|%s|%s|%s|%s' "$id" "$driver" "$dt" "$pci"
  if [ "${lumen_detect_only:-}" = 1 ]; then
    printf '\n'
    return
  fi

  gpu_field state "$dev/power/runtime_status"
  state=$value
  gpu_field active "$dev/power/runtime_active_time"
  gpu_field suspended "$dev/power/runtime_suspended_time"
  if [ -n "$pci" ]; then
    # Some PCI sysfs reads take a runtime PM reference.
    if [ "$state" = active ]; then
      case "$driver" in
        amdgpu)
          gpu_field busy "$dev/gpu_busy_percent"
          gpu_field used "$dev/mem_info_vram_used"
          gpu_field total "$dev/mem_info_vram_total"
          ;;
        i915)
          for card in "$dev"/drm/card[0-9]*; do
            [ -d "$card" ] || continue
            gpu_field mhz "$card/gt_act_freq_mhz"
            gpu_field min_mhz "$card/gt_min_freq_mhz"
            gpu_field max_mhz "$card/gt_max_freq_mhz"
            break
          done
          ;;
        xe)
          gt="$dev/tile0/gt0/freq0"
          gpu_field mhz "$gt/act_freq"
          gpu_field min_mhz "$gt/min_freq"
          gpu_field max_mhz "$gt/max_freq"
          ;;
      esac
    fi
    printf '\n'
    return
  fi

  # Prefer the domain named after the device. Never select an arbitrary
  # first clock if several domains (e.g. a bus clock) are present.
  freq="$dev/devfreq/$id"
  if [ ! -d "$freq" ]; then
    set -- "$dev"/devfreq/*
    if [ "$#" = 1 ] && [ -d "$1" ]; then
      freq=$1
    elif [ "$#" = 1 ]; then
      # Some vendor kernels only expose the domain through a class link.
      # Check the parent rather than taking an unrelated matching name.
      for path in /sys/class/devfreq/*; do
        [ -d "$path/device" ] && [ "$path/device" -ef "$dev" ] || continue
        if [ -d "$freq" ]; then freq=; break; fi
        freq=$path
      done
    fi
  fi
  if [ -d "$freq" ]; then
    gpu_field hz "$freq/cur_freq"
    gpu_field min "$freq/min_freq"
    gpu_field max "$freq/max_freq"
    gpu_field levels "$freq/available_frequencies"
    gpu_field governor "$freq/governor"
  fi
  case "$driver $dt" in
    *mali*|*panfrost*|*panthor*|*lima*)
      gpu_field model "$dev/gpuinfo"
      if [ "$state" = active ] && [ -d "$freq" ]; then gpu_field rk_load "$freq/load"; fi
      ;;
    *nvgpu*|*nvidia,*)
      [ "$state" != active ] || gpu_field tegra_load "$dev/load"
      ;;
    *kgsl*|*adreno*)
      for k in "$dev"/kgsl/kgsl-3d* "$dev"/kgsl-3d* "$dev" /sys/class/kgsl/kgsl-3d*; do
        case "$k" in /sys/class/*) [ "$k/device" -ef "$dev" ] || continue ;; esac
        [ -r "$k/gpuclk" ] || [ -r "$k/gpu_busy_percentage" ] || continue
        gpu_field model "$k/gpu_model"
        if [ "$state" = active ]; then
          gpu_field kgsl_hz "$k/gpuclk"
          gpu_field kgsl_busy "$k/gpu_busy_percentage"
        fi
        break
      done
      ;;
  esac
  printf '\n'
}

# Driver links also find devices with nonstandard names. Match platform
# device names separately for unbound device-tree nodes.
for drv in /sys/bus/platform/drivers/*; do
  case "${drv##*/}" in
    lima|panfrost|panthor|mali*|adreno|kgsl*|v3d|vc4_v3d|nvgpu*|powervr|pvr*|etnaviv-gpu)
      for node in "$drv"/*; do
        [ "${node##*/}" = module ] || gpu_sample "$node"
      done ;;
  esac
done
for node in /sys/bus/platform/devices/*; do
  case "${node##*/}" in
    *gpu*|*mali*|*v3d*|*kgsl*|*adreno*|*.ga10b|*.gv11b|*.gp10b|*.gm20b|*.gk20a|*.gc|*pvr*) gpu_sample "$node" ;;
  esac
done
for drv in amdgpu radeon i915 xe nouveau; do
  for node in /sys/bus/pci/drivers/"$drv"/*:*; do gpu_sample "$node"; done
done
# Follow class aliases to the real parent. Skip the primary DRM nodes:
# display controllers are not evidence of a GPU.
for link in /sys/class/devfreq/*/device /sys/class/drm/renderD*/device \
    /sys/class/kgsl/kgsl-3d*/device /sys/class/misc/mali[0-9]*/device; do
  [ -r "$link/uevent" ] || continue
  # PCI GPUs were enumerated via the bus. Avoid a readlink process for
  # each accelerator on multi-GPU servers.
  [ ! -e "$link/config" ] || continue
  node=$(readlink -f "$link" 2>/dev/null) || continue
  gpu_sample "$node"
done
true
