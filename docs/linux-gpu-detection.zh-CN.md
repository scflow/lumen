# Lumen GPU 识别与监控方案

Lumen 按内核驱动和可读接口识别 GPU。换一台使用相同驱动的盒子，通常可以直接复用探针。换内核、设备树或驱动后，同一块板子也可能只剩部分读数。以下覆盖范围指代码支持与模拟测试，真机验证情况见文末。

## Windows 桌面版与 ARM64 服务端

Windows 桌面版内嵌 Hub，与 ARM64 服务端使用同一套 SSH 探针、数据结构和前端。Windows 通过 SSH 管理 Linux 设备时，使用下文的 Linux 采集路径。Windows 本机通过 NVML 采集 NVIDIA 实时数据，并复用每五分钟一次的 [Win32_VideoController](https://learn.microsoft.com/en-us/windows/win32/cimwin32prov/win32-videocontroller) 清单，无需为每次采样启动 PowerShell。

[Windows 显卡面板](../crates/collector/src/hardware.rs) 使用 [PCI 设备标识](https://learn.microsoft.com/en-us/windows-hardware/drivers/install/identifiers-for-pci-devices)，匹配 Intel、AMD、NVIDIA 和 Qualcomm 的厂商号。NVML 已提供设备时，面板跳过 CIM 的 NVIDIA 项。其他受支持的 PCI 显卡只显示设备身份和驱动，暂未采集 Windows GPU 引擎负载。CIM 的 AdapterRAM 是 32 位字段，不能据此确定大容量显存。

从 v0.3.11 起，[硬件清单](../crates/core/src/lib.rs) 按设备实例 ID 排除 GPU 组中的 ROOT、SWD 虚拟显示设备。同型号实体显卡仍按独立实例计数。旧 Agent 上报的清单采用相同规则。Hub 读取旧基线时先排除虚拟显示设备，避免升级后误报丢卡。变更时间线隐藏对应的旧记录，保留数据库原始历史。

## 为什么 N1 的规则不够用

原探针只查 `*.gpu`、`gpu` 和 `*.mali`，只保留一个 Arm 兼容串，硬件清单固定填 Arm。由此会漏掉 `17000000.ga10b`、`*.v3d` 和厂商自定义名称，也无法区分同一设备的多条兼容串。另一方面，DRM 设备可能只负责显示，名称中带 Mali 的 [DP500 等显示处理器](https://github.com/torvalds/linux/blob/master/drivers/gpu/drm/arm/Kconfig) 也不应计入 GPU。

## 采集路径

1. [共享 shell 探针](../crates/collector/src/platform_gpu.sh) 从 platform 和 PCI 驱动目录、常见设备名、devfreq、DRM render、KGSL 与 Mali misc 的设备链接发现候选。类链接先回到父设备，同一设备只采一次。遵循 [Linux sysfs 访问规则](https://docs.kernel.org/admin-guide/sysfs-rules.html)，设备身份使用内核设备名或 PCI 地址，避免依赖 `card0`、`renderD128` 等枚举序号。
2. 从 `uevent` 读取驱动、设备树兼容串和 PCI 信息。缺失时分别尝试驱动链接和以 NUL 分隔的 `of_node/compatible`。[Rust 分类器](../crates/collector/src/platform_gpu.rs) 统一处理连接测试和正式采样。连接测试只送身份字段。设备名、架构、单独安装的命令行工具都不足以确认型号。
3. 读取 [runtime PM](https://docs.kernel.org/power/runtime_pm.html) 状态和累计时间。按照 [devfreq ABI](https://github.com/torvalds/linux/blob/master/Documentation/ABI/testing/sysfs-class-devfreq) 读取频率、调频上下限、可用档位与策略。优先选择与设备同名的频域，其次选择唯一关联域。多个候选无法区分时省略频率。休眠时保留的档位只作参考。
4. 只有运行时状态为 `active` 才读取驱动负载、KGSL 当前时钟和 PCI 性能指标。单位、范围或格式不明时留空，有效的 0% 正常展示。状态检查与指标读取之间仍可能发生电源切换，应在目标内核验证采集是否影响休眠。
5. 本机 Hub、Agent、Linux SSH、OpenWrt 都复用温度探针。GPU 发现无需额外 SSH 连接、Python、root、debugfs 或图形上下文。设备采样沿用原有超时控制，本机或 SSH 的温度探针失败时保护已有平台 GPU 清单。硬件清单的详细扫描仍依赖既有的 Python 探针。

## 驱动覆盖表

| 设备或驱动 | 识别依据 | 额外读数与边界 |
|---|---|---|
| N1、其他 Mali-400/450 | [lima](https://github.com/torvalds/linux/blob/master/drivers/gpu/drm/lima/lima_drv.c)、`arm,mali-400/450` | N1 保留电源状态、累计时间、频率范围及档位。缺少负载计数器时不计算使用率 |
| Amlogic、Rockchip、其他 Mali | [panfrost](https://github.com/torvalds/linux/blob/master/drivers/gpu/drm/panfrost/panfrost_drv.c)、[panthor](https://codebrowser.dev/linux/linux/drivers/gpu/drm/panthor/panthor_drv.c.html)、Mali 厂商驱动、设备树 | 优先用 [kbase 的 gpuinfo](https://github.com/rockchip-linux/kernel/blob/develop-5.10/drivers/gpu/arm/bifrost/mali_kbase_core_linux.c) 和明确型号。已知 [RK3568](https://docs.radxa.com/en/rock3/rock3a) 与 [RK3588](https://docs.radxa.com/rock5/rock5b/radxa-os/mali-gpu) 的 GPU 兼容串分别映射 G52、G610。[晶晨 G12 通用设备树](https://github.com/torvalds/linux/blob/master/arch/arm64/boot/dts/amlogic/meson-g12-common.dtsi) 只给出 Bifrost 时显示架构 |
| Rockchip 厂商内核 | [5.10](https://github.com/rockchip-linux/kernel/blob/develop-5.10/drivers/devfreq/devfreq.c) 和 [6.1](https://github.com/rockchip-linux/kernel/blob/develop-6.1/drivers/devfreq/devfreq.c) 的 `load_show` | Mali 对应的 `devfreq/load` 形如 `37@600000000Hz`，取 37%。裸数字不作推断 |
| Qualcomm Adreno | [adreno、qcom,adreno、qcom,kgsl-3d0](https://github.com/torvalds/linux/blob/master/drivers/gpu/drm/msm/adreno/adreno_device.c) | [KGSL](https://android.googlesource.com/kernel/msm/+/86e532604d9465e4b0fcf69a150a11185f606ff1/drivers/gpu/msm/kgsl_pwrctrl.c) 提供时读取型号、GPU 时钟与带 % 的负载。单独的 msm 显示设备不计入 |
| Raspberry Pi 等 VideoCore | [vc4_v3d](https://codebrowser.dev/linux/linux/drivers/gpu/drm/vc4/vc4_v3d.c.html)、[v3d](https://codebrowser.dev/linux/linux/drivers/gpu/drm/v3d/v3d_drv.c.html) 或 Broadcom 的 V3D 节点 | 通用电源与频率字段按需显示。只有 vc4 显示节点时不认定存在 3D 核心 |
| Jetson 系列 | nvgpu、[GA10B 等设备树标识](https://developer.nvidia.com/docs/drive/drive-os/6.0.9.1/public/drive-os-linux-sdk/common/topics/util_setup/nvgpu_device_tree.html) | 按 [NVIDIA Jetson 时钟文档](https://docs.nvidia.com/jetson/archives/r35.5.0/DeveloperGuide/SD/Clocks.html) 将设备 `load` 从 0–1000 换算为 0–100%。不将 VIC、NVDEC 当成 GPU |
| Imagination 与 Vivante | [PowerVR](https://codebrowser.dev/linux/linux/drivers/gpu/drm/imagination/pvr_drv.c.html)、[etnaviv-gpu](https://codebrowser.dev/linux/linux/drivers/gpu/drm/etnaviv/etnaviv_gpu.c.html) | 家族识别与通用读数。暂不推算每个核心的利用率 |
| AMD PCI | amdgpu、radeon 与对应 PCI 厂商号 | amdgpu 可读 [gpu_busy_percent](https://docs.kernel.org/gpu/amdgpu/thermal.html) 与[字节单位的 VRAM](https://github.com/torvalds/linux/blob/master/drivers/gpu/drm/amd/amdgpu/amdgpu_vram_mgr.c)。不根据 PCI 总线判定是否为独显。radeon 仅基础状态 |
| Intel PCI | [i915](https://github.com/torvalds/linux/blob/master/drivers/gpu/drm/i915/gt/intel_gt_sysfs_pm.c) 与 [xe](https://docs.kernel.org/gpu/xe/xe_gt_freq.html) | i915 读取 `gt_act_freq_mhz`，Xe 读取 tile0 的 GT0 实际频率和上下限。请求频率与实际频率分开，暂不聚合多个 GT |
| NVIDIA PCI | nouveau 或 NVML | nouveau 仅基础状态。专有驱动支持 NVML、版本冲突恢复和进程归属 |

## 面板与数据

- 保留 `platform_gpus` 接口名，增加 `bus`、`vendor`、可选的 `util_pct`、`vram_used_bytes` 和 `vram_total_bytes`。旧 Agent 缺省为 Arm 平台设备。PCI 设备的完整型号以硬件清单为准。当前单次最多返回 16 个 sysfs 设备、每卡最多读取 64 个频率项。
- 设备名称和驱动变化进入硬件基线，PCI 设备直接使用现有 PCI 清单。实时面板和主机摘要覆盖 sysfs，NVML 历史、显存合计及进程曲线保留原有口径。临时负载、频率和电源状态不触发硬件变更记录。
- Linux SSH 采集遇到 NVIDIA 驱动版本冲突时，依次尝试同版本系统库、用户目录副本和同一用户进程仍在使用的 nvitop 私有临时库。即使 nvitop 已退出，只要其他进程仍映射原文件，探针就能验证和复用它。显卡页显示当前来源，驱动告警保留到默认库恢复。
- 非 root 账户首次通过临时库读到所有可见卡的 UUID 和有效显存总量后，探针会尝试保存到远端的 `~/.local/share/lumen/nvml/libnvidia-ml.so.<内核驱动版本>`，已有文件不会被覆盖。之后不再依赖临时库或运行中的进程。用户目录不可写时仍可临时采集。Hub 环境变量 `LUMEN_SSH_NVML_CACHE=0` 禁止新增缓存，`1` 还会在正常采集时提前保存匹配的系统库。修改后重启 Hub 生效。
- [RK3588](https://github.com/torvalds/linux/blob/master/arch/arm64/boot/dts/rockchip/rk3588-base.dtsi) 和 [RK356x](https://github.com/torvalds/linux/blob/master/arch/arm64/boot/dts/rockchip/rk356x-base.dtsi) 的 `gpu-thermal` 等独立热区进入已有温度历史。它们与 NVML 核心、CPU 和 SoC 分列，不按序号绑定某一张卡。同名热区沿用温度探针的最高值合并规则。
- [Panfrost](https://docs.kernel.org/gpu/panfrost.html) 和 [Panthor](https://docs.kernel.org/gpu/panthor.html) 的作业统计默认关闭以节电。Lumen 不会开启 profiling。若后续增加进程视图，应单独处理 [DRM fdinfo](https://docs.kernel.org/gpu/drm-usage-stats.html) 的客户标识、共享文件描述符、计数器差分和权限缺口，不能直接把进程累计时间相加当成整卡利用率。

## 下一批硬件

| 优先级 | 对象 | 建议验证与实现 |
|---|---|---|
| 高 | N1 与其他盒子的 eMMC | 先验证 [boot0、boot1 与数据区](https://docs.kernel.org/driver-api/mmc/mmc-dev-parts.html) 是否共用序列号。现有磁盘清单按序列号或 WWID 建键，重复键可能让整组扫描失效。按物理卡归并后，低频读取内核提供的 [life_time 与 pre_eol_info](https://github.com/torvalds/linux/blob/master/drivers/mmc/core/mmc.c)，保留等级，避免推算剩余天数 |
| 高 | RK3588 等平台的 NPU | 为 [Rocket](https://www.kernel.org/doc/html/latest/accel/rocket/index.html) 和厂商 RKNPU 单列加速器清单。先验证 [accel 设备](https://docs.kernel.org/accel/introduction.html)、驱动与电源状态，再按来源接入负载。NPU 不计入显卡数量 |
| 中 | 媒体盒子的 VPU、视频编解码单元 | 按 [V4L2 解码器](https://docs.kernel.org/userspace-api/media/v4l/dev-stateless-decoder.html) 与厂商接口区分编解码、摄像头和显示控制器。先做能力清单，工作负载需独立计数器 |
| 中 | 多 GT Intel、较新 Jetson、混合显卡主机 | 验证 GT/频域拓扑与 NVML、sysfs 双重暴露。保留可核对的总线身份，避免根据产品名合并两块相同型号的卡 |

## 验证与交付边界

[采集测试](../crates/collector/src/platform_gpu/tests.rs) 用临时目录模拟驱动、类链接和设备树。Linux 下实际执行 `sh`，覆盖 N1 休眠与保留档位、多个发现入口、无驱动、多频域、KGSL、Jetson、AMD 与 Intel。Hub 测试覆盖连接测试、混合显卡、采样失败、硬件清单去重及零额外基线写入。可在 Linux 项目根目录运行以下命令。

```sh
cargo test --locked -p lumen-core -p lumen-collector -p lumen-hub --lib
npm --prefix web run check
```

Windows 实机测试验证了两张 RTX 3090 分别显示，两个虚拟显示输出均被排除。原生 WebView2 测试在 800 × 560 窗口中同时验证模拟的 Mali、AMD 和 NVIDIA 数据。

斐讯 N1 实机运行 v0.3.11 时只识别到一块 Arm Mali-450，驱动为 `lima`。隔离测试读到了 125–744 MHz 的 7 个频率档位。采集前后设备均处于 `suspended` 状态，`runtime_active_time` 没有增加。升级后硬件清单中无重复设备，也未触发本机 GPU 驱动告警。

后续真机验收建议覆盖以下场景。

1. 在 N1 上持续观察空闲时的 runtime PM 计数、单次耗时和 SSH 连接数，确认长时间采集不唤醒 GPU、无重复设备和漏采。
2. 对照 RK3588 厂商内核和主线内核，分别检查 `gpuinfo`、`devfreq/load`、温度热区与缺失字段。对比一次已知空闲和一次正常图形负载。
3. 在树莓派、Adreno、Jetson 及 AMD/Intel 混合主机上核对设备数、指标单位和休眠行为。用普通账户重测，确认权限受限时仍能采集 CPU、温度和其他设备。
