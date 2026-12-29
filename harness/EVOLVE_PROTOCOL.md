# 轻量递归协议

参照 [Google Research Harness²](https://github.com/google-research/harness2) 与[论文](https://arxiv.org/abs/2610.14224)的任务内对照和跨任务经验机制。此实现使用本地文件、Rust 门禁与 Python 标准库。没有后台代理、网络调用或自动批准。先遵守 [硬护栏](GUARDRAILS.md)。常规作业直接按 [DOT.md](../DOT.md) 执行。

## 上下文预算

brief 根据 design.json 的 building_type 选择 routes.json 对应业态卡，另外只插入两张短专项卡和至多两条匹配的 verified 经验。每卡正文限 240 字。可在 brief.md 单列 harness_scale=small、medium、large 或 complex。未标规模只取通用经验。只维护 MAIdesign:harness:begin 与 end 之间的参考段，保留正文。业务需求与硬护栏优先。已开始的任务冻结该段，之后重跑 brief 才更新。不要粘贴整个经验库。

## Propose

只有硬门禁失败 gate_failure、连续返工 repeat_rework、视觉短板 visual_defect、首次新业态 new_typology 或复杂户型 complex_plan 才启动。每次任务先做一轮。记录具体失败点、受影响图位、拟改善指标和不得下降的指标。保留基线 A，最多两个正交候选。单一原因只开一个。不得把随机多轮搜索当证据。

- B 为工程向。改变一个作业种子，或修改 lighting 中的 mount_pitch、expand_mounts、budget 之一。可核对布局、流线和灯位。保持所有验收限值、采样高度、光度参数与天空条件。
- C 为审美向。只在 furniture_preferences.default 或 by_theme 的一个组团修改一种风格、用途、冷暖或单项权重。按真实视角复核 60/30/10、局部留白、家具层次、玩偶与花卉。权重变动引起的加权分涨幅不能作为改善证据。
- 若在取得配方和合法种子前就失败，保存错误与逐图缺陷，先按 TOOL_GUIDE.md 修复输入。不能以失败替代 accepted.json。涉及外观、SVoxel 结构或房间划分的修正需独立重走正式门禁，跨口径结果不得以数值差批准。失败对成功属于排障记录，证据不全不入库。

## Probe

可选工具需要 Python 3.10 或更高版本。命令从解压包根目录或源码根目录执行。常规 Dot 作业只依赖原有二进制。在私有 job 下准备最小补丁，例如 B 文件为 {"lighting":{"mount_pitch":2}}，C 文件为 {"furniture_preferences":{"by_theme":{"conversation":{"purpose":"music"}}}}。选择与基线不同的参数。单候选时省略另一项。

```sh
python scripts/harness.py check
python scripts/harness.py probe --job job --trigger visual_defect --b job/B.json --c job/C.json
```

工具将限定输入写到 job/.harness-probes/随机编号/ 中，输出路径记作 P。A、B、C 只获得 brief.md 与 design.json。清单固定原输入及候选配置的摘要。自动种子使用原作业 plan 已保存的值。不复制图、review、成品或缓存。替换输入前先结束旧探针。每个目录单独按正式门禁走完外观确认、结构生成与装修验收，各自外观通过后才将同一份原配方复制为各自的 recipe.json。若使用新版线框，同时复制同一份 curves.json 或 SVoxel_curves.schem 到各自作业根目录。禁止以另一种输入替换或混用。比较前核对原输入、种子与候选摘要。若参考段变动，先重做正式 brief 并重新开探针。禁止脚本合成图、自动填写观察或搬运批准。探针产物放在 P/delivery 下，各自用不同文件名，不作交付。

从当前版本的应用包运行以下命令，把 P 替换为上述实际路径。每个候选都单独与 A 比较。需要保留私有快照时，将标准输出以 UTF-8 保存为 P/comparison-B.json 或 P/comparison-C.json。

```sh
python scripts/harness.py diff_metrics P/A/.maidesign/accepted.json P/B/.maidesign/accepted.json --recheck
```

只读检查会分别调用同版 dot check，核对完整报告、请求与 review.json 原始摘要。返回所有数值叶子的 before、after、diff，新增或缺失数值的差为 null。分区按 zone、房间按 room、光场按 area 与 y、观察按 slot 对齐。无稳定标识的序列按原下标，属人工复核项。observations 含每张图的原始观察，仅限本机。禁止把这些快照提交或直接复制进经验库。

夜间和日间均匀度、天空保留率、有效采光占比越高越好。中心对称误差、相邻差、最大空方阵越低越好。缺失或不一致的硬门禁、不可比较的基线、明确回归、缺图或未重验均阻断。退出码 0 仅允许进入人工复核，3 表示诊断或阻断，2 表示输入或工具错误。省略 --recheck 可比较旧报告，结果仅作诊断。只改善审美时，先对照真实图件说明具体改善、逐项排除回归，禁止用单个量化分替代。仅在 Dot 完成人工复核后加 --visual。工具仍要求两份成品不同、内景观察有差异、两次 check 通过且没有量化回归。没有任何改善证据时保留 A。

## Compose

人工复核每个板块的功能主件与款式、覆盖和双向留白、动线、灯光上下界与层间梯度、色板、逐台净空、视觉焦点和所有逐图结论。硬门禁必须全部通过。明确正向证据、人工逐项核实零回归后，才允许将最小改动合并到正式 job 的 design.json。工具永不自动合并。若 B、C 各自有效，不能推定组合有效。先将组合视为待复验方案，与 A 同条件复验。发生回归恢复 A 和原有图件关联。重新 plan → review → finish → check，涉及外观或配方时回到更早门禁。正式交付仍只有一个整体 .schem。

在清理前完成去标识证据录入。再用 python scripts/harness.py clean P 删除本轮探针。失败、取消和放弃也执行清理。命令仅处理带匹配标记的本轮目录。保留正式作业、用户输入与最后可信配置，不清除他人的子目录。

## 跨任务治理

经验源为仓库 harness/EXPERIENCE.md。可在应用副本本地积累，重新打包前人工核对并同步至源码。使用完整包在清理前写入单个去标识记录。一次作业至多 2 条，没有新证据就不写。只在新修错、新业态首通或真实提分时使用。不要为了填满库而虚构数据。

```sh
python scripts/harness.py record job/lesson.json --baseline P/A/.maidesign/accepted.json --candidate P/B/.maidesign/accepted.json
```

每次仅追加一个独立任务。命令自动重验两份收据、核对业态、结构摘要、逐图槽位集合，并在完整差值表中查找对应数值对。before 与 after 用相同的末级指标名，如 uniformity。必须包含至少一个明确改善项。仅有视觉改善时同样须经人工确认，再加 --visual 并记录实际观测差异。已有两份合格证据后可单独升级状态。失效时用保留全部原证据且 status 改为 deprecated 的同一记录执行 record job/lesson.json，无需重跑旧作业。

| 字段 | 要求 |
|---|---|
| id、reason | 1 至 48 位英文数字、连字符或下划线。reason 仅 fix、first_pass、improvement |
| scope | building_type 取 routes.json 英文键，scale 取前述档位或 all，stage 取正式阶段名 |
| symptom、minimal_edit | 分别不超过 120、160 字。指出位置、缺陷与一处可撤回改动 |
| target_component | home、service、quiet、court、layers、light、tool_guide 或 workflow。不得指向护栏与门禁 |
| evidence | 非空数组。每项含去标识 task_id、真实结构 base_hash、同名数值字典 before 和 after、逐图 reviews 数组、checked、regression、improvement。每张含 slot、before、after，覆盖 exterior、每个 floor-NN 和 room-NNN。摘要须去标识。checked 必须为 true，regression 必须为 false。improvement 说明具体获益 |
| status | 初次仅 probation。追加独立任务与不同结构摘要后才可 verified。相同作业重跑、种子变化或换文件名均不计。出现回归立即改 deprecated，撤回技能或指南中的相应建议并恢复可信配置 |

每条记录写入前由 Dot 对照两份私有验收和所有逐图记录，不能凭摘要证明主观事实。用相同 id 追加证据，不能覆盖旧证据或复活已弃用条目。每次变更执行 check。24 条活跃或总计 32 条时停止新增。优先合并同范围同症状，保留证据和 ID。仍超限时人工复核最久未复验的 probation，移入忽略的 .harness-private/ 存档。不得静默挤出 verified。合格经验可人工提炼到对应短卡，保留可回滚出处。回归后将失效条目和已提炼建议一起撤回。
