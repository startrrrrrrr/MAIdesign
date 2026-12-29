# 工具排障速查

先看返回 JSON 的 error、组团名、坐标和第一个失败项。单个输入拼写错误可直接纠正。出现反复返工、硬门禁失败或明显视觉缺陷时，按 [协议](EVOLVE_PROTOCOL.md) 保留原始证据。

| 阶段与症状 | 常见根因 | 最小修法 |
|---|---|---|
| brief 报 brief.md is empty、ambiguous harness markers | 用户正文缺失或参考段标记不成对 | 恢复原始正文，清理损坏的参考段，重新 brief。不凭参考段编造需求 |
| brief 报 changed guardrails、missing harness 或 invalid lesson | 包版本混用、护栏变动或经验字段不合规 | 恢复同版完整包，执行外壳 check。核对经验状态、任务 ID 与结构摘要 |
| review 报 missing drawing request 或 drawing request changed | 作业、输入或版本对应的请求不同 | 重新运行对应 brief 或 plan，使用返回的 directory，按该清单逐图复核 |
| review 报 duplicate views、images changed 或 outdated review | 重复视角、图片摘要或请求 ID 过期 | 重画有问题的单图，再次 review 生成模板，重新观察并写入 review.json。不能改摘要过关 |
| shell 报 ambiguous wireframe 或 Windows-only | 曲线和导出件同时存在，或 Linux 只有 Windows 曲线输入 | 只保留一种线框输入。Linux 使用 SVoxel_curves.schem。两端都要有实体 recipe.json |
| shell 报 wireframe conflict 或 audit mismatch | 原点错位、不同材质占同一格或导出件被替换 | 对照世界坐标、清单坐标、原始 Offset 和材质，修改输入后重过门禁。不要手改成品 |
| shell 报 expected svoxel.recipe.v1、base_hash mismatch 或 structure changed | 配方版本不符、坐标系错误、结构被手改 | 回到 SVoxel 核对 recipe、门窗和保护体积，更新结构来源。外观有变化时从 brief 重新开始 |
| plan 报 unassigned building functions、public/private floor assignment | 楼层、业态或房间指定与结构不符 | 复核各层地坪与 function。还原真实业态与公私分层，不能改成 passage |
| 沉浸家具报 changed furniture model、invalid model metadata | 模型缺失、跨版本缓存或主实体摘要不符 | 用同版包的公开模型与启动脚本重试，检查 MAIDESIGN_FURNITURE。私人 NBT 不替换随包模型 |
| finish 报 missing essential families、no complete accessible 或 blocked refrigerator | 岛台、冷藏、收纳或正面操作位互相挤占 | 复核 required_families、入口、层高和窗前保留区。尝试同族紧凑款或调整真实开口 |
| finish 报 darken floor or lighten walls、conflicting timber | 板材明度次序或木材体系冲突 | 调整 SVoxel 墙、地、顶基底，保持低反差和同温，再走外观与结构流程 |
| finish 报 lighting rejected、uniformity、symmetry 或 window_blocked | 挂点被占、灯组缺少对称伙伴或高柜遮窗 | 逐平面比对暗点与对称点，查吊藤和挂点，留出侧光，按需要调整允许的挂点密度。保持所有阈值 |
| finish 报 master/proxy、tabletop 或 doll | 代理错位、缺少承托、朝向错误或模组未声明 | 核实原生主件、台面剩余和实际模组。回到配置与图件，禁止补写代理与验收 |
| check 报 delivery receipt mismatch、changed audit sheet 或 differs from replay | 版本、种子、图件、结构或成品已变化 | 对照原输入恢复可信版本。按修改范围重新复核、finish 与 check，禁止覆盖无关交付件 |
| diff_metrics 报 missing proof 或 comparison set | 只有旧收据、图件未保留、口径不同或换了结构 | 保留诊断，找回两套完整私有作业。同任务重新 check。跨结构只能分别说明，不能直接宣称提分 |
