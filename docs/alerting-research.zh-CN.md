# Lumen 告警与通知需求调研

> 本文记录开发前的调研和设计建议。已实现的检测范围、开关和使用步骤见[通知配置指南](notifications.zh-CN.md#选择告警规则)。

**建议先让用户可靠地知道哪台主机失去联系、哪个服务出了问题、什么时候恢复，以及还有哪些问题没解决。** 对多卡训练主机，显卡消失、训练失败和磁盘写满，比 GPU 利用率长期接近 100% 更值得打断用户。

本文对照 7 家云厂商、通用监控产品、GPU 与任务系统的公开文档，以及当前 Lumen 工作区。社区反馈用于验证具体场景。下文的优先级、时间和默认开关是面向 Lumen 的设计建议，未统计市场占比或用户需求频次。

**阅读入口**　[主机上下线](#主机上下线) · [现有功能](#现有功能) · [35 个场景](#需求清单) · [通知策略](#通知策略) · [系统盘与启动诊断](#启动诊断) · [实施顺序](#实施顺序)

<a id="主机上下线"></a>

## 一、先回答掉线、上线和恢复

| 用户遇到的情况 | 建议行为 | 何时再次提醒 |
| --- | --- | --- |
| 新主机第一次连接成功 | 记录「首次接入成功」，默认在应用内展示，可订阅消息 | 同一主机只记一次，Hub 重启不重复报上线 |
| 添加后从未成功连接 | 显示「首次连接失败」，区分认证、地址解析、连接超时和采集失败 | 首次成功时发「连接已建立」，不计算虚构的停机时长 |
| 原来在线，随后一直联系不上 | 记录最后成功时间，短暂中断先复核，达到条件后通知「主机失联」并写明 SSH 或 Agent | 持续未恢复时按策略提醒，恢复后发一条「主机重新上线」 |
| SSH 登录可用，但 GPU 或 Docker 取不到数据 | 发「采集异常」，保留最后有效时间 | 相应探针重新返回有效结果后单独恢复 |
| 网络恢复，但容器或服务仍不可用 | 先报「主机重新上线」，列出待复查项 | 复查后只通知仍异常的服务，已有事件沿用原编号 |
| 服务器在两次检测之间完成重启 | 新启动标识确认后报「检测到重启」 | 同一次启动只发一次。如果还发生过失联，在上线消息中合并说明 |
| 主机在线，训练进程被系统终止 | 有明确 OOM 记录时立即通知受影响对象和时间 | OOM 是发生过的事实。跟踪中的任务或服务重新运行后再报状态变化 |
| 数据源停止上报、机器休眠、Hub 刚重启 | 标为「待确认」或「监控中断」，保留最后已知故障 | 有新证据后再确认状态，避免一批假掉线或假恢复 |
| 用户进入维护、停用规则、删除主机 | 记录操作原因，维护期静默，停用或删除时按操作结束跟踪 | 不发送「已恢复」。维护结束后复查仍存在的问题 |

**区别在于证据。** SSH 无法连接可能来自网络、认证或远端 SSH 服务。Agent 没有上报也可能是采集进程停止。只有云厂商状态、系统日志或其他独立证据能支持更具体的原因。依据见 [阿里云心跳失败说明](https://help.aliyun.com/zh/cms/cloudmonitor-1-0/support/how-do-i-troubleshoot-the-heartbeat-check-failure-that-is-reported-by-the-cloudmonitor-agent)、[Azure 虚拟机告警](https://learn.microsoft.com/en-us/azure/azure-monitor/vm/monitor-virtual-machine-alerts)、[腾讯云事件与恢复分类](https://cloud.tencent.com/document/product/248/87527) 和 [Netdata 通知类型](https://learn.netdata.cloud/docs/alerts-%26-notifications/notifications/centralized-cloud-notifications/manage-notification-methods)。

## 二、云厂商解决了哪些问题

| 厂商 | 官方材料中的能力 | 值得 Lumen 采用的做法 |
| --- | --- | --- |
| 阿里云 | [实例事件](https://help.aliyun.com/zh/ecs/user-guide/instance-event-notification)区分运维、生命周期和抢占释放。[报警规则](https://help.aliyun.com/zh/cms/cloudmonitor-1-0/user-guide/create-an-alert-rule)支持无数据处理与持续告警再通知。[通知策略](https://help.aliyun.com/zh/cms/cloudmonitor-1-0/user-guide/create-a-notification-policy)支持多种联系人和群渠道。 | 分开配置主机状态变化、资源阈值和消息接收人。提供同一故障的提醒间隔。 |
| 腾讯云 | [CVM 事件清单](https://cloud.tencent.com/document/product/248/87527)明确标出事件有没有恢复概念，覆盖不可达、重启、OOM、磁盘只读、丢包等。[通知模板](https://intl.cloud.tencent.com/zh/document/product/248/63047)可复用。 | 持续故障有开始和结束，一次性事件只记录发生。按主机组复用通知设置。 |
| 华为云 | [主机告警规则](https://support.huaweicloud.com/usermanual-ces/ces_01_0042.html)支持出现告警、恢复正常和数据不足处理。[告警状态](https://support.huaweicloud.com/ces_faq/ces_faq_0004.html)区分自动及人工处理。 | 区分恢复、确认、未知和手动结束，避免用单一的「已解决」掩盖原因。 |
| AWS | [EC2 状态检查](https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/monitoring-system-instance-status-check.html)分开判断底层系统、实例和云盘。[状态变化事件](https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/monitoring-instance-state-changes.html)提供启停等信息。[CloudWatch](https://docs.aws.amazon.com/AmazonCloudWatch/latest/monitoring/alarms-and-missing-data.html)支持不同的缺失数据策略。 | 主机、服务、磁盘可以各自出现故障。云端明确启停与本地推测失联分开显示。 |
| Microsoft Azure | [虚拟机监控](https://learn.microsoft.com/en-us/azure/azure-monitor/vm/monitor-virtual-machine-alerts)区分平台可用性和 Agent 心跳。[Resource Health](https://learn.microsoft.com/en-us/azure/service-health/resource-health-alert-monitor-guide)跟踪资源健康。 | 心跳中断时保留其他可用性证据，注明检测来源。 |
| Google Cloud | [无数据策略](https://docs.cloud.google.com/monitoring/alerts/metric-absence?hl=en)、[可用性检查](https://docs.cloud.google.com/monitoring/uptime-checks?hl=en)和[暂停通知](https://docs.cloud.google.com/monitoring/alerts/snooze)分别解决数据缺口、应用不可达与计划维护。 | 即使 CPU 图表还在更新，也要能发现应用已经无响应。 |
| DigitalOcean | [Uptime](https://docs.digitalocean.com/products/uptime/getting-started/quickstart/)覆盖不可达、响应延迟和证书过期。 | 普通用户只需选一个服务和期望状态，就能得到有意义的提醒。 |

云厂商还能直接看到宿主机故障、计划迁移、抢占回收、实例欠费等事件。纯 SSH 或 Agent 部署通常缺少这些信息。若后续对接云事件，再启用对应规则，避免从一次断连猜测这些原因。可参考[阿里云 ECS 系统事件总表](https://help.aliyun.com/zh/ecs/user-guide/summary)。

## 三、通用工具和用户反复提到的需求

| 场景 | 参考资料 | 对产品的启示 |
| --- | --- | --- |
| 主机、服务与容器 | [Zabbix Linux](https://www.zabbix.com/integrations/linux)、[systemd](https://www.zabbix.com/integrations/systemd)、[Docker](https://www.zabbix.com/integrations/docker)、[Docker 事件](https://docs.docker.com/reference/cli/docker/system/events/) | 除 CPU 和内存，还要看重启、时间漂移、服务失败、容器异常退出、重启循环和健康检查。 |
| 家庭服务器、多台 VPS | [哪吒通知](https://nezha.wiki/guide/notifications.html)、[哪吒服务监控](https://nezha.wiki/guide/services.html)、[Uptime Kuma](https://github.com/louislam/uptime-kuma) | 关注离线、流量配额、HTTP/TCP、Ping、DNS、响应内容和证书。 |
| 漏报与误报 | [Grafana 的无数据和错误状态](https://grafana.com/docs/grafana/latest/alerting/fundamentals/alert-rule-evaluation/nodata-and-error-states/)、[触发与恢复等待](https://grafana.com/docs/grafana/latest/alerting/fundamentals/alert-rule-evaluation/)、[Datadog 恢复阈值](https://docs.datadoghq.com/monitors/guide/recovery-thresholds/) | 有效采样与未知状态分开。报警和恢复可使用不同阈值及等待时间。 |
| 维护及批量故障 | [Prometheus Alertmanager](https://prometheus.io/docs/alerting/latest/alertmanager/)、[Icinga 主机依赖](https://icinga.com/docs/icinga-2/latest/doc/03-monitoring-basics/) | 相同原因合并通知，主机失联时抑制依赖它的子告警。维护期间继续记录事实。 |
| 持续未处理 | [Datadog 再通知](https://docs.datadoghq.com/monitors/notify/?lang_pref=en)、[PagerDuty 升级](https://support.pagerduty.com/main/docs/escalation-policies)、[Zabbix 恢复通知](https://www.zabbix.com/documentation/current/en/manual/config/notifications/action/recovery_operations) | 已确认只代表有人在处理。严重问题无人确认时再次提醒，恢复时通知原接收方。 |
| 定时任务和备份 | [Healthchecks.io](https://healthchecks.io/docs/)、[AWS Backup](https://docs.aws.amazon.com/aws-backup/latest/devguide/backup-notifications.html) | 能发现任务执行失败、持续过久、根本没有运行，以及最后成功备份过旧。 |
| GPU 硬件与计算任务 | [阿里云 GPU 巡检](https://help.aliyun.com/zh/ecs/user-guide/ecagent-gpu-inspection-im-ops-best-practice)、[NVIDIA DCGM](https://docs.nvidia.com/datacenter/dcgm/latest/learn/modules/health-monitoring.html)、[Slurm 作业状态](https://slurm.schedmd.com/job_state_codes.html)、[SageMaker 训练事件](https://docs.aws.amazon.com/sagemaker/latest/dg/automating-sagemaker-with-eventbridge.html) | 分开看硬件健康、训练结果、资源是否空闲。训练进程消失不代表任务成功。 |
| 告警链路本身 | [Prometheus 监控实践](https://prometheus.io/docs/practices/alerting/)、[Watchdog](https://runbooks.prometheus-operator.dev/runbooks/general/watchdog/)、[EventBridge 失败重试](https://docs.aws.amazon.com/eventbridge/latest/userguide/eb-rule-retry-policy.html) | 检测器、通知发送端、外部接收端均可能失效。至少提供失败记录、有限重试和可选外部心跳。 |

**社区反馈也提供了容易被忽略的例子。** Uptime Kuma 用户提出[整台主机掉线只希望收到一条](https://github.com/louislam/uptime-kuma/issues/5452)，以及[恢复时希望知道中断了多久](https://github.com/louislam/uptime-kuma/issues/7558)。Beszel 用户希望发现[容器停止或反复重启](https://github.com/henrygd/beszel/issues/40)、[系统服务失败](https://github.com/henrygd/beszel/issues/1813)，也反映了[指标在阈值附近波动时反复通知](https://github.com/henrygd/beszel/issues/1921)。[Overseer](https://github.com/viktor-shcherb/overseer) 则展示了共享 GPU 用户想在资源释放时收到提醒的场景。这些是公开需求案例，不能用来推断用户比例。

<a id="现有功能"></a>

## 四、Lumen 当前实际能做什么

以下以本次工作区源码为准，包含尚未发布的功能。未读取个人告警配置，也未对真实服务器或通知渠道做故障演练。

| 现状 | 对使用者的影响 |
| --- | --- |
| [告警引擎](../crates/hub/src/alerts.rs)有 10 种预设，新安装默认启用主机失联、采集异常、内存过高、磁盘空间不足、容器不健康、GPU 热降频。CPU 高负载、GPU 温度、显存、GPU 利用率默认关闭。 | 有基础阈值和状态检测，缺少事件源和按目标监测的服务。已经修改过的规则按用户配置执行。 |
| [主机列表](../crates/hub/src/ring.rs)对有成功记录的远程主机使用 30 秒在线窗口。默认失联规则按最后联系计算 60 秒，约每 2 秒检查一次。未联系过的主机也会计时。 | 状态栏可能先显示离线。失联默认约 60 秒触发，不需要再叠加 30 秒。40 秒后就重连可能没有外发消息。把失联阈值调到 10 秒也绕不过在线窗口。 |
| [SSH 采集](../crates/hub/src/ssh_poller.rs)失败后另测远程 shell。通信和采集都失败时，重试等待逐步增至 120 秒。 | 「电脑能 SSH 进去，GPU 数据采不到」可以和失联分开。长期离线后重新上线的发现可能再等两分钟左右，另加调度和探测耗时。 |
| 已触发的持续事件在正常读数到来后产生恢复记录。[通知分发](../crates/hub/src/notifications.rs)检查渠道是否启用、主机、原规则级别和「发送恢复消息」。 | **已经支持失联与恢复成对通知。** 需要配置匹配的渠道。短暂断连、首次上线、快速重启没有独立通知，恢复通常靠首次正常读数，容易在临界点波动。 |
| [事件存储](../crates/hub/src/storage.rs)持久化活动告警，Hub 重启后可继续跟踪。现有事件起点是正式触发时间。 | 现有「持续时间」会略去触发前的等待期。建议分别显示最后正常、首次异常、确认告警、确认恢复四个时间。 |
| 当前按主机、规则、对象去重，持续异常通常只通知一次。发送通过异步任务执行，保留结果日志。 | 缺少持续提醒、确认、维护、依赖抑制和可靠重投。渠道变更后，恢复消息也可能投给没收到原告警的渠道。 |
| [指标数据](../crates/core/src/lib.rs)已包含运行时间、部分磁盘延迟和温度、网卡、GPU 标识及进程、容器退出码和重启次数。不同平台可用字段不同。 | 能较快补一批功能。仍需标记探针是否成功、数据是否完整、当前系统是否支持，不能把缺失值当作零。 |
| [本机进程采集](../crates/collector/src/system.rs)及 [Linux SSH 采集](../crates/hub/src/ssh_poller.rs)会裁剪进程列表。当前采集到的开放端口也因平台而异。 | 进程从前 40 名中消失后仍可能在运行。指定服务需额外按目标检查。本地监听端口存在，也不能证明用户能访问该服务。 |

### 一个容易误判的例子

假设 09:00:00 最后一次联系成功，09:00:08 首次探测失败，09:01:00 确认失联，09:04:00 恢复联系，09:04:10 复核正常。现有实现按告警触发算到首次正常约为 3 分钟。用户更关心从最后联系到恢复约 4 分钟，以及哪些服务还没恢复。实际断网点落在采样间隔内，消息应注明「约」或直接列出时刻。

<a id="需求清单"></a>

## 五、建议的需求清单

P0 优先保障基本可靠性，P1 补常用场景，P2 面向特定硬件、部署或团队。**优先级与是否默认推送分开。** 即使标为 P0，仍需有适用的数据源、经过选择的监控对象和启用的通知渠道。

### P0　先覆盖失联、意外中断和恢复

| 场景 | 发现后怎么通知 | 恢复条件或终点 | Lumen 还要补什么 |
| --- | --- | --- | --- |
| 01 主机失联 | SSH 或 Agent 持续无响应，严重 | 连续成功后发「重新上线」，附上中断窗口 | 保留原有规则，补轻量复查、失联时间与恢复确认 |
| 02 首次接入与首次失败 | 成功只记一次，失败时给出可操作原因 | 首次成功后关闭接入失败事件 | 持久化是否曾成功，区分 Hub 启动与新机器 |
| 03 服务器重启 | 发现新启动实例时通知一次，说明证据 | 同一次重启不重复发，不产生「重启已恢复」 | 增加启动标识，运行时长仅作辅助，过滤缺值与乱序 |
| 04 监控异常 | SSH 认证失败、Agent 心跳丢失、单个探针超时分开描述 | 对应路径重新验证成功 | 记录失败类别、最近成功和监测来源 |
| 05 关键指标停止更新 | 主机在线但先前正常的必需数据持续缺失 | 同一探针连续给出有效值 | 每个探针应区分成功、失败、不支持、过期状态，保留先前告警 |
| 06 服务不可用 | 用户选定的 TCP 端口、HTTP 地址持续失败 | 指定检查连续成功，HTTP 可校验状态码或响应内容 | 独立服务检查，显示从哪里探测，按目标启用 |
| 07 重要容器非预期停止 | 期望常驻的容器停止、异常退出、健康检查失败 | 容器重新运行且健康检查通过，未配置检查时注明仅已运行 | 利用容器状态和退出码，排除一次性任务和计划停机 |
| 08 容器反复重启 | 一段时间内多次重启，合为一条 | 稳定运行一段时间 | 重启次数变化与容器重建分开，必要时接入 Docker 事件 |
| 09 磁盘即将写满 | 按挂载点结合已用比例和可用容量，根分区优先 | 空间稳定回到安全范围 | 允许每个盘独立阈值，排除虚拟及临时盘，展示剩余 GB |
| 10 关键挂载丢失或变为只读 | 训练盘、备份盘消失或挂载模式意外改变，严重 | 预期设备和挂载模式都恢复 | 指定应存在的挂载，增加读写属性和完整性检查 |
| 11 内存紧张及进程被杀 | 内存持续紧张按状态报警，有明确内核 OOM 证据时立即报告被杀对象 | 内存恢复单独通知，已发生的终止写入事件 | 接入系统或容器事件，内存百分比不能证明 OOM |
| 12 GPU 消失或不可用 | 已知设备缺失、整机 NVML 失败分开通知 | 原设备重新出现且可读，或采集恢复 | 记录期望显卡清单，优先按 UUID 对象跟踪，避免索引变化误报 |
| 13 GPU 过热与热降频 | 温度持续过高、明确热降频时告警 | 温度回落且热降频信号稳定消失 | 结合现有两类规则去重，根据设备配置阈值 |
| 14 通知投递失败 | 本地记录失败原因和重试状态，必要时走备用渠道 | 重投成功或用户处理配置问题 | 持久化待发送消息，防止反复向坏渠道报告自身失败 |
| 15 监控端失去联系 | 独立接收端发现 Hub 心跳过期 | 收到新心跳后发「监控已恢复」 | 提供可选的外部心跳地址或第二个监控节点，避免失去监控后全程静默 |

### P1　常用增强项

| 场景 | 建议检测方式 | 默认策略 |
| --- | --- | --- |
| 16 关键进程、systemd、Windows 服务 | 按服务名或目标进程单独检查期望状态、实例数和异常重启 | 用户点选常驻服务 |
| 17 磁盘 inode 耗尽、空间增长过快 | 检查剩余 inode 和近期净增长，估算耗尽时间，样本不足时停用预测 | Linux 和支持的文件系统按需开启 |
| 18 磁盘 I/O 性能下降 | 同时观察读写延迟、请求量和繁忙度，排除预热样本 | 有持续 I/O 时判断，吞吐量高本身不报警 |
| 19 CPU、内存、Swap 压力 | 结合每核负载、可用内存、换页和等待情况 | 服务器和计算节点用不同预设 |
| 20 设备过热 | CPU、硬盘、主板传感器分别设阈值，识别读数不可用 | 按可用传感器启用 |
| 21 网络质量与网关 | 关键网卡断链、丢包、延迟、DNS、网关连通性 | 只选实际使用的接口和目标，避免虚拟网卡变化刷屏 |
| 22 带宽与每月流量 | 持续接近上限、月流量达到预算、异常突增 | 用户指定网卡、额度与重置日期，处理计数器清零 |
| 23 HTTPS、域名和应用可用性 | 证书剩余时间、解析结果、响应时间、指定关键字和 JSON 字段 | 与现有 HTTP 检查复用，证书按阶段提醒 |
| 24 GPU 严重硬件事件 | 驱动 Xid、不可纠正 ECC、PCIe 和 NVLink 错误增量 | 有相应事件源才开启，按错误类型分级 |
| 25 训练或推理任务结束 | 按作业标识、容器或明确选择的进程跟踪开始、结束、失败、取消、超时 | 用户主动订阅，无法确定结果时只报告已结束 |
| 26 GPU 资源空闲与疑似卡住 | 连续空闲、指定显存释放、显存占用高但计算长时间停滞 | 单独订阅。空闲发信息，停滞需结合任务进度或心跳 |
| 27 备份与计划任务 | 应到未到、失败、运行超时、距上次成功过久 | 指定计划与宽限期，下一次成功后恢复 |
| 28 多机同时失联、频繁上下线 | 同一站点或网关短时出现多台异常，或同一主机反复变化 | 归并提醒并列受影响对象，能核实共同原因后再标记根因 |

### P2　按部署扩展

| 场景 | 适用对象和限制 |
| --- | --- |
| 29 物理盘与阵列健康 | NAS、存储服务器。关注 SMART、NVMe 健康、介质错误、RAID 降级及重建失败。需硬件和读取权限支持，参考 [Netdata SMART](https://learn.netdata.cloud/docs/collecting-metrics/collectors/storage-and-filesystems/s.m.a.r.t.) 和 [MD RAID](https://learn.netdata.cloud/docs/collecting-metrics/collectors/storage-and-filesystems/md-raid)。 |
| 30 供电与散热 | 有 UPS 或管理控制器的服务器。关注断电、电池不足、风扇和冗余电源异常，未报告传感器不等于转速为零。 |
| 31 时间、系统及登录异常 | 时钟偏差、内核错误、意外关机、连续登录失败。仅订阅必要的系统事件，不推送凭据或原始命令。 |
| 32 动态环境变化 | 地址变更、关键配置变化、新增或替换硬件。默认只进事件历史，允许按对象订阅。 |
| 33 服务质量 | 有业务统计时关注错误率、延迟、访问量、容量压力和推理队列积压。参考 [Google SRE 监控实践](https://sre.google/sre-book/monitoring-distributed-systems/)。 |
| 34 云端生命周期 | 有云事件接入时支持维护、迁移、停机、抢占回收、续费提醒。 |
| 35 团队协同 | 多人值班、联系人组、按时间和责任人分派、升级与交接，个人部署保持简单。 |

<a id="通知策略"></a>

## 六、通知如何做到及时、清楚、不过量

以下数值是建议的起始值，后续需用不同主机的真实采样间隔和故障演练校准。

| 类型 | 建议触发 | 建议恢复或再次发送 |
| --- | --- | --- |
| 远程主机失联 | 默认沿用最后成功后 60 秒，至少有两次失败或持续心跳缺失。正常 SSH 采集失败时另做轻量检查。 | 离线期间每 10～15 秒做一次低成本可达性复查，加入随机错峰和全局上限。首次成功显示「复核中」，连续两次成功通知上线。认证错误另行处理，避免连续尝试。 |
| 明确的严重事件 | 收到内核 OOM、关键设备丢失、文件系统转只读、硬件严重告警时立即记录，有充分证据即通知 | 不等下一轮平均值。按来源事件标识去重，同一故障的后续变化追加到原事件。 |
| 服务和任务 | 任意一次明确的失败事件可立即报告。普通连通性检查可在连续 2～3 次失败再通知。 | 连续成功两次后恢复。任务结束以调度器、退出码或主动回报为准。 |
| 资源压力 | 例，内存使用率超过 90% 持续 5 分钟，结合可用内存与换页活动判断 | 低于 85% 持续 2 分钟再恢复，避免反复跨过同一条线。 |
| 待处理的严重告警 | 首次通知后，15 分钟仍未确认可再提醒一次，1 小时后可改投备用渠道 | 已确认后停止催办。严重程度升级、真正恢复时仍通知。普通警告默认不重复。 |
| 多台机器同时异常 | 短时间内同一组多台失联，优先检测 Hub 和共同网关。高优先级首报不等待聚合窗口 | 30 秒内追加受影响清单，按批次汇总恢复和未恢复对象。没有证据时仅标「多机同时失联」。 |
| 发送失败 | 超时、临时网络错误、限流及部分服务端错误进入有上限的退避重试，尊重服务端等待要求 | 凭据错误直接提示修复。同一事件按渠道有序投递，断网期间已恢复的故障可补一条完整摘要。 |

### 在界面上只让用户做必要选择

1. **选关心的对象**。所有主机、主机组、单台服务器、指定服务、挂载点、容器、训练任务。普通用户从主机详情直接选目标，自动填名称与标识。
2. **选希望收到的消息**。默认勾选失联与重新上线、严重故障和故障恢复。首次上线、每次重启、任务完成、GPU 空闲独立订阅。是否推送与事件历史分开。
3. **选发送位置**。沿用现有飞书、Telegram、Webhook。优先增加无需填写地址的 Windows 系统通知，之后考虑邮件、企业微信、钉钉。桌面端退出或断电时，本机通知无法代替外部监控。
4. **预览成对消息并测试**。允许模拟失联、重新上线、磁盘只读、GPU 异常，明确标记为测试。实际发送由用户主动触发。
5. **在事件详情处理**。提供查看证据、确认、静默一小时、进入维护、查看发送记录。用户确认或静默时不改变机器健康状态。

消息首行写主机名、受影响对象与结论。正文只给关键证据、时间、持续时长、当前影响和一个下一步。完整日志留在受控详情页。原渠道停用后尊重停用状态。渠道只记录平台是否接受，不能假定用户已阅读。

**示例 · 同一事件的三次变化**

> **严重 · 训练节点 01 失联**
>
> 最近一次 SSH 成功在 09:00，已连续 60 秒未响应。其他节点通信正常。管理口仍可访问，机箱显示通电。
>
> 建议查看远程控制台和最近的系统盘事件。

> **重新上线 · 训练节点 01**
>
> 09:04 恢复联系，两次检查通过，通信中断约 4 分钟。启动标识已变化。4 张显卡均已识别，训练服务仍在复查。

> **仍需处理 · 训练服务未启动**
>
> 主机已在线，训练服务两次检查均失败。上一次任务没有返回退出状态，训练结果未知。

---

<a id="启动诊断"></a>

## 七、系统盘异常、整机卡死和无法启动如何接入

**对承担长时间训练任务的物理机，建议把关键日志异机保存、系统盘异常和已有 BMC 的只读接入提前到首批。** 第五节的 P2 针对全量硬件兼容与高级诊断。基础场景无需先接入一整套硬件管理平台。

云厂商也在区分运行中的系统日志和系统外的启动证据。[Azure Boot Diagnostics](https://learn.microsoft.com/en-us/azure/virtual-machines/boot-diagnostics)提供串口日志及启动画面，[AWS EC2](https://docs.aws.amazon.com/AWSEC2/latest/UserGuide/troubleshoot-unreachable-instance.html)可利用控制台输出与截图排查不可达实例。裸机可用主板管理控制器（BMC）与远程日志补足这一层。不同主板或固件的能力差异很大。

### 用户怎样开启

在单台主机详情中提供「故障诊断」入口，列出系统日志、系统盘、主板管理、工作负载四项能力。每项显示可用、未启用、权限不足或暂时不可达，附带上次成功时间。先展示当前能判断的内容，用户无需自己编写日志关键词。

- **仅使用现有 SSH**。检查当前账号能否读取内核日志、启动历史和磁盘信息。重连后补查，提示用户断联期间存在空白。远端通过本机 IPMI 设备读到传感器，只能证明当时操作系统内可读。
- **开启关键日志异机保存**。选择常在线接收端，列出发送范围，验证一条测试事件能否到达。当前桌面版 [Hub 默认绑定本机回环地址](../crates/desktop/src/main.rs)，若需要接收远端推送，应增加独立的已鉴权接收路径或复用受控日志服务。不直接对外开放现有管理界面。
- **连接主板管理口**。从独立监测端只读核验机箱状态、历史事件、传感器和可用启动信息，逐项展示结果。只有管理网络可达、权限满足时，才能在操作系统无法启动时持续监控。没有串口或启动阶段数据时，提供人工查看远程控制台的入口。
- **关联训练任务**。由用户指定任务或进度信号，区分进程存在、进度推进和作业最终结果。没有可用的进度信号时，不从显卡暂时空闲推断作业失败。

### 四路证据

| 从哪里看 | 收集内容 | 可以回答什么 | 盲区 |
| --- | --- | --- | --- |
| 另一台常在线的 Hub 或探针 | SSH、Agent 心跳、指定服务、同网络其他主机和管理口的独立连通性 | 主机何时失去响应，影响范围多大，是否恢复 | 单一探测点无法证明机器断电或硬盘损坏 |
| 系统内部 | Linux 内核与指定服务日志、启动标识、关键挂载、磁盘延迟、阻塞任务、I/O 压力、训练心跳 | 失联之前有无存储、内核、驱动、任务异常 | 用户态卡死、内核挂死或断网后，最后几条日志可能无法送达 |
| 主板管理口 | 机箱电源状态、系统事件日志（SEL）、温度、风扇、电压、冗余电源、可用的重启和开机自检事件 | 操作系统失联期间机器是否通电、有没有报告硬件事件或启动尝试 | 需要独立可达的管理链路与待机供电。主板未必能看到系统 NVMe、启动项细节或控制台字符 |
| 恢复后的补查 | 上次及本次启动日志、SMART 和 NVMe 错误增量、实际系统盘标识、引导项变化、失败服务、任务结果 | 是否重启，哪里仍有故障，哪些证据能补齐 | 上次日志可能未持久化、已轮转或损坏。重启后设备正常无法证明故障时正常 |

### 建议优先识别的信号

| 信号组合 | 消息应如何描述 | 不能直接推出的结论 |
| --- | --- | --- |
| 根盘 NVMe 请求超时、控制器重置、块设备 I/O 错误 | 「系统盘出现读写异常」，标设备和重复次数。标识稳定时关联到真实根盘，LVM、RAID 等映射不确定时写明设备名 | SSD 物理损坏 |
| 文件系统报错、日志中止或由可写转为只读 | 「根分区转为只读」或「关键数据盘不可写」，列出挂载点与证据 | 具体坏盘或控制器型号 |
| 任务长时间阻塞、磁盘延迟突增、I/O 压力升高 | 「系统 I/O 持续阻塞」，显示同窗口内存、换页和磁盘情况 | 某个 Agent 或进程一定是根因 |
| 内核崩溃、锁死、OOM、PCIe 严重错误、GPU Xid | 记录内核或驱动实际报告的类型、设备和时间，按严重性处理 | 所有 PCIe 或 Xid 事件都意味着硬件损坏 |
| 日志采集心跳消失，但任务进度仍推进 | 「日志采集异常，工作负载仍有心跳」。同时检查远端转发和采集权限 | 仅凭一段时间没有新日志判断死机 |
| 主板短时间内上报多级告警，随后解除 | 合并同传感器的多级阈值记录，保留最高级别、原始读数和解除时间 | 三个等级是三次事故，或读数已经独立证实为真实电压 |
| BMC 显示通电，SSH 与 Agent 均无响应 | 「主机通电，操作系统暂不可达」。补充已知硬件事件，提示查看控制台 | 操作系统一定死机，或 BIOS 正在卡住 |
| 有明确上电或重启证据，超过启动宽限期仍无系统心跳 | 「开机后未确认系统上线」。有自检或串口错误时追加对应证据 | 仅凭超时断言无启动盘 |
| 控制台显示 PXE 启动失败或引导设备错误 | 「启动失败，观察到网络启动尝试」，建议核对设备枚举、引导项和顺序 | 仅凭 PXE 报错确认 NVMe 掉盘。参见 [Intel 网络启动错误说明](https://www.intel.com/content/dam/www/public/us/en/documents/application-notes/ethernet-controllers-boot-agent-app-note.pdf#page=17) |
| BMC、SSH 和 Agent 全部中断 | 「主机与管理口均不可达」，对照网关、同站点设备和独立供电信息 | 机房停电，除非另有供电证据 |
| SSH 重新可用，但原系统盘、训练盘、显卡或任务状态异常 | 「已恢复联系，仍有待处理项」，逐项列出 | 全机已恢复或中断的作业已成功完成 |

### 怎么保住故障前的证据

- **先做轻量接入。** 在现有 Linux SSH 采集旁增加有时间和条数限制的增量日志读取，按主机、启动标识、日志游标去重。首次连接建立基线，历史事件标为补录。同一批数据被截断或权限不足时提示证据缺口。日志读取失败不可耽误可用性检测。参考 [Ubuntu journalctl](https://manpages.ubuntu.com/manpages/jammy/man1/journalctl.1.html) 和 [systemd 日志存储策略](https://www.freedesktop.org/software/systemd/man/latest/journald.conf.html)。
- **重要节点实时外送。** Agent 在机器还能运行时把筛选后的内核与服务事件送到异机接收端。也可复用 [rsyslog](https://docs.rsyslog.com/doc/configuration/modules/omfwd.html) 或 [systemd-journal-upload](https://www.freedesktop.org/software/systemd/man/latest/systemd-journal-upload.service.html) 接入匹配的接收服务。独立数据盘只作缓冲，整机卡死时无法靠它实时通知。严格限制采集内容、速率、队列和保留时间，避免全量收集命令行、密钥、私有路径与业务日志。
- **把硬件事件也存到异机。** 从已授权的管理网络读取 SEL、机箱状态和必要传感器。首次只导入历史，后续去重，考虑日志满、清空、编号回绕与 BMC 时钟偏移。短暂越限可能落在两次采样之间，要读取事件记录。参考 [IPMI 工具手册](https://manpages.ubuntu.com/manpages/jammy/man1/ipmitool.1.html)、[Zabbix IPMI](https://www.zabbix.com/integrations/ipmi) 及 [Redfish 数据模型](https://redfish.dmtf.org/schemas/v1/DSP0268_2023.3.html)。只在设备实际支持时启用 Redfish 启动进度或订阅。管理口隔离，使用最小权限，不自动重启、清日志或更改引导项。参见 [NSA 与 CISA 的 BMC 防护指南](https://www.nsa.gov/Press-Room/Press-Releases-Statements/Press-Release-View/Article/3426648/nsa-and-cisa-release-guide-to-protect-baseboard-management-controllers/)。
- **异常时保存现场。** 建议保留前 15 分钟和恢复后 5 分钟的关键指标与脱敏事件，记录来源时间、接收时间、时钟偏差和采样缺口。按关键设备跟踪 NVMe 错误明细与计数增量。[smartctl 手册](https://manpages.debian.org/bookworm-backports/smartmontools/smartctl.8.en.html)说明，控制器复位或断电后，错误明细可能丢失，而累计条目数仍保留。
- **按证据展示结论。** 时间线把已确认事实、可能原因、仍缺证据和下一项只读检查分开。有直接证据时通知具体故障，无直接证据时保留「原因未确认」。数据源分级可参考 [Kubernetes Node Problem Detector](https://kubernetes.io/docs/tasks/debug/debug-cluster/monitor-node-health/)、[Linux I/O 压力](https://docs.kernel.org/6.1/accounting/psi.html)、[PCIe 错误等级](https://docs.kernel.org/PCI/pcieaer-howto.html) 和 [NVIDIA Xid 目录](https://docs.nvidia.com/deploy/xid-errors/latest/analyzing-xid-catalog.html)。
- **最后再做深度崩溃诊断。** 对有需求且具备条件的 Linux 机器，接入已有 [netconsole](https://docs.kernel.org/networking/netconsole.html)、[pstore](https://docs.kernel.org/6.1/admin-guide/pstore-blk.html) 或 [kdump](https://docs.kernel.org/admin-guide/kdump/kdump.html) 的结果。它们分别依赖可用网络与内核、合适的持久化后端、预先配置的崩溃转储环境，无法保证硬死机或突然断电时留有记录。

<a id="实施顺序"></a>

## 八、建议的实施与验收顺序

**第一批先验证日常通知。** 统一掉线和上线的计时，补独立重启事件、稳定恢复、防抖、断网补发和「全部主机同时离线」保护。用 20 秒短断、90 秒长断、快速重启及 Hub 休眠回放验证。长断只产生一对通知，快速重启即使未达到失联时长也能留下一次记录。

**同时用一台物理训练机做只读试点。** 接入 Linux 关键日志、异机保存、系统盘及 GPU 清单、管理口硬件事件。使用脱敏历史样本和模拟时间线验证。模拟日志突然中断、设备重置、三秒电压告警、启动超时、控制台 PXE 报错。预期是区分运行期事故与启动期事故，任何一项单独出现都不会被写成已确认的掉盘根因。

**第二批覆盖用户选定的工作负载。** 端口、HTTP、重要容器、服务、磁盘和训练任务。模拟主机恢复但其中一个服务未启动，系统只报告该服务仍异常。再模拟健康运行中的训练进程离开资源排行，不能发退出通知。

**最后扩展跨设备和协作能力。** 增加更多硬件与系统日志适配、备份和证书、按组分发和外部心跳。模拟接收端限流、断网期间已恢复、主渠道失效和 Hub 完全退出，核对顺序、补发、失败记录与独立通知路径。
