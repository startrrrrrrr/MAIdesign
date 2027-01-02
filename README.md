# MAIdesign · 需求与布局联合求解

开发版 0.3.0。按[已确认的架构与数学模型](docs/model.md)从 SVoxel 工作台双文件、用户需求与[自有家具数据](furniture/README.md)计算家具布局。每件家具保留独立身份，房间和套组组织成员。所有输出计划都要通过独立验收。

| 目标 | 委托中的 `coupling.method` | 结果 |
| --- | --- | --- |
| 求给定规则状态下的完整联合分布 | `exact`，默认 | 完整求和后报告边际概率和双向条件核，按关联抽样 |
| 在较大空间内求一个可行布局 | `metropolis` | 有限次转移后的坐标、冻结情况与验收报告，省略全局概率 |

`FEASIBLE` 表示具体布局通过硬条件复核。`trace.distribution` 为 `EXACT` 时才有完整的概率报告。详见[耦合计算与复算方式](docs/coupling.md)。

## 先看矩阵

在仓库根目录运行 PowerShell。构建使用 Rust 1.89 或更新版本。已有可执行文件时可以从第二行开始。

```powershell
cargo build --release --locked --target-dir .\target
$mai = '.\target\release\mai.exe'
& $mai activate --input .\examples\activation.json
& $mai activate --input .\examples\demand.json
```

[六规则示例](examples/activation.json)把多人用餐锁定为 1，空间、套组、规格各层之间有双向作用。[客餐厅示例](examples/demand.json)使用从交接包 `research/furn/W.csv` 转换的 [14 × 9 矩阵](models/furn.json)。四个初始条件会分别趋向 A、B、C、D。每次都从初值计算，报告中给出方程残差、固定点误差和没有驱动的节点。

## 用真实建筑运行

需要 SVoxel 1.4.0 的 `examples/workbench` 两层住宅样例。已有同级 `svoxel` 仓库时，可直接运行下方脚本。

```powershell
.\examples\house\demo.ps1 -Workbench 'D:\github\svoxel\examples\workbench'
```

脚本会新建 `jobs\house-时间`，依次生成空间快照、需求平衡结果、桌椅的完整联合分布、手写布局验收和 20 件家具的有限步布局。输出计划都由独立进程重新读取验收。可用 `-Exe` 指定已编译的程序，`-Seed` 指定种子，`-OutDir` 指定新的输出目录。

| 输出 | 查看内容 |
| --- | --- |
| `equilibrium.json` | 四种初值的激活向量与残差 |
| `coupled.json` | 桌椅精确枚举的概率、条件核、坐标索引和选择依据 |
| `solve.json` | 20 件家具的规则条件、房间层级、转移计数与最终权重 |
| `layout.json`、`audit.json` | 最终坐标及独立验收结果 |
| `pair.json`、`snapshot.json`、`sofa.json` | 双文件绑定、空间快照和家具测量契约 |

也可以分步操作。

```powershell
$mai = '.\target\release\mai.exe'
$wb = 'D:\github\svoxel\examples\workbench'
$job = '.\jobs\matrix'
& $mai pair --job $job --building "$wb\building.schem" --regions "$wb\building.regions.json"
& $mai snapshot --job $job --out "$job\snapshot.json"
& $mai catalog --model sofa
& $mai solve --job $job --brief .\examples\house\coupled.json --seed 66 --with-matrices --out "$job\pair-plan.json"
& $mai solve --job $job --brief .\examples\house\house20.json --seed 66 --out "$job\layout.json"
& $mai check --job $job --brief .\examples\house\house20.json --plan "$job\layout.json"
& $mai audit --job $job --brief .\examples\house\brief.json --placements .\examples\house\manual.json --out "$job\manual.plan.json"
```

`--out` 仅新建文件。求解命令把计划写入该文件，报告写到标准输出。精确模式的 `--with-matrices` 会在报告中加入 W、投影矩阵、双向条件概率和坐标索引。`check` 和 `audit` 共用独立验收入口。建筑与分区可分两次选择，顺序不限。部分替换会暂停作业，`pair --job $job --cancel` 可以撤回。旧稿缺少反向绑定时需核实后加 `--confirm-legacy`。

## 如何给需求和规则

- [桌椅委托](examples/house/coupled.json)给可选餐椅 0.2 的在场总先验，邻接与朝向通过特征影响联合权重。`trace.condition.state` 记录本次采用的规则状态。`trace.posterior.presence.guest` 给出该状态下的放椅概率。
- `demand.starts` 给出初值。可通过 `coupling.state` 点名初值，或给每个起点提供 `prior` 指定离散初值分布。多个平衡点缺少这两项信息时，`activate` 可以查看各平衡点，`solve` 会提示补充。
- [住宅委托](examples/house/house20.json)展示独立实例、套组与跨房间约束。把一般偏好写进 `terms`，只有必须成立的关系才写进 `hard_relations`。

## 迁移旧委托

委托、计划和规则版本分别升级至 `mai.brief.v3`、`mai.plan.v3` 和 `mai.rules.v3`。旧 G 求解器已移除。迁移时更新委托版本，删除 `pool`，按目标选择上述方法。原来明确设置了 `allow_rearrange=false` 的组改用 `lock_shape=true`，其余组移除旧开关。旧计划需用原始 `placements` 重新验收，不能直接修改计划版本号。

规则状态在计算布局之前确定。旧版曾将不同规则状态与布局一起归一化，两个版本的概率口径不同。详细约定见[数据与验收](docs/contract.md)。

## 回归测试

```powershell
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo test --release --locked --test benchmark05 -- --ignored --nocapture
$env:MAI_WB_EXAMPLE = 'D:\github\svoxel\examples\workbench'
cargo test --release --locked -- --include-ignored --nocapture
```

`benchmark05` 从楼面掩码重建交接包的单椅实验。完整测试还包括缺席先验、跨房间套组、第三件家具的边际化、SVoxel 双文件、更改固定需求及可用空间的对照、两种通行模式各 256 个种子、百件合成场地和预算中断。

## 范围

规则激活是模型输出，初值分布与示例系数均属于实验参数。没有用玩家行为做标定。当前产物为 JSON 计划和验收报告，未实现游戏成品投影、工作台回写或图形界面。使用点与建筑整格支撑有工程近似，尚未在游戏内验证。自有材料适用 [MAIdesign 非商业共享许可协议](LICENSE)。
