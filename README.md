# MAIdesign 0.4.0

MAIdesign 是 Minecraft 的本地命令行应用。它根据 SVoxel 的建筑结构规划内饰和照明，验收后输出一份整栋 Sponge v3 蓝图。

## 下载与启动

从 [GitHub Releases](https://github.com/startrrrrrrr/MAIdesign/releases/tag/v0.4.0) 下载与平台对应的应用 ZIP，完整解压后在包根目录操作。应用已编译，随附 SVoxel 和 35 款由公开代码生成的沉浸家具模型。运行工具无需安装 Rust 或 Python。在游戏内查看家具需要安装兼容的 Immersive Furniture，使用 PC 或治疗仪还需要 Cobblemon，使用玩偶需要 PokeBlocks。

| 系统 | 应用包 | 查看命令帮助 |
|---|---|---|
| Windows x64 | MAIdesign-0.4.0-Windows-x64.zip | `.\run.cmd` |
| Dot / Linux x64 | MAIdesign-0.4.0-Dot-Linux-x64.zip | `sh run.sh` |

GitHub 自动提供的 Source code 用于开发。需要运行程序时请选择上表中的平台包。

**使用 Dot 请先读 [DOT.md](DOT.md) 和 [AGENTS.md](AGENTS.md)。** 新包使用 `sh run.sh brief --job ./job` 或 `run.cmd brief --job .\job` 开始，空参数只显示帮助。作业模板见 [examples/dot/design.json](examples/dot/design.json)。严禁把作业图、客户输入和私用模型缓存提交仓库。

Dot 先画外观并逐张复核。shell 调用 SVoxel。plan 根据实测结构列出各楼层俯视和每个功能板块内景。Dot 画完复核后，finish 才可发布单个 .schem，check 重新核对。每次改动后按对应阶段重新执行。程序会检查文件与复核记录，对图像内容的判断由 Dot 负责。

## 工程与兼容性

从源码编译使用 `cargo build --release --locked`。将编译所得程序、同平台的 SVoxel 和 scripts 下对应启动器放入同一目录。源码不含私有 NBT 缓存。原 0.1.0 底层 CLI 仍可用于开发。它们没有新工作流的图像与交付关卡，不用于 Dot 成品交付。下面是底层参数参考，生产配置以 DOT.md 为准。

## 房间如何分配

| building_type | 首层优先 | 上层优先 |
|---|---|---|
| residential / 住宅 | 客厅、厨房 | 卧室、卫浴 |
| hotel / 酒店 | 接待、用餐 | 客房、卫浴 |
| office / 办公 | 前台、会议 | 工位、阅读 |
| cafe / 咖啡馆 | 用餐、备餐 | 阅读、休息 |

默认使用住宅配置。可传入 `examples/hotel.json`、`examples/office.json` 或 `examples/cafe.json`。自动模式按可落脚层、连续净空、顶面和围护状况识别室内，按高度分层，同层优先把较大空间分给主功能。若一层只有大开间，先切成逻辑功能区。足够大的单区会继续沿长边分成两组，长边至少 14 格、短边至少 7 格。自动识别属于启发式推断，可能把连廊或错层划错，生产工程宜显式给定房间。

`rooms` 可按 `examples/two-storey.json` 指定。每个 `bounds` 为闭区间 `[最小X,地板上第一格Y,最小Z,最大X,顶板下最后一格Y,最大Z]`，不含外围墙和上下楼板。所有坐标取自清单。程序兼容 SVoxel 的局部零点与 NBT 的原始 Offset，二者会写进 `coordinate_frame`，导出保留原偏移。显式输入只处理列出的范围，`unassigned_functions` 列出本次未覆盖的业态功能。

`function` 支持 living、kitchen、bedroom、bath、reception、dining、meeting、work、study、reading、lounge、care、training、passage。客厅围绕地毯与茶几组织沙发和电视墙，次组团可设置书桌与书柜。卧室从床位向两侧安排床头柜，大房间再设置学习区。厨房围绕操作台布置洗切烹饪，卫浴围绕防滑垫布置盥洗。

每组从几何中心开始按距离试位，最多偏移两格，尝试四种朝向，完整落位才通过。每个物件有父房间、子组团、锚点、偏移和角色。检查门窗与楼梯的声明净空、地板支撑、预留使用位置、摆放后房间可走格的四邻域连通性。Dot 验收还会从入口沿可站立格和真实阶梯寻找跨层路径。该几何检查不模拟角色物理。工具不移动墙、填补门洞、补楼梯或替换已有方块。

## 照度场与硬约束

默认验收面为地板上第 2 格，可用 `heights` 添加平面。遍历每个有效室内列，在参考面排除实体遮住的采样点。对全部会照到该点的光源求和。单灯贡献为 `gain × level × T × h / d³`，其中 d 为三维距离，h 为灯高出采样面的高度，T 为射线逐格累积透射率。等高或位于平面下的光源不照亮朝上的水平面。新增灯具的水平有效半径为 `beam_slope × h`。不透明实体挡光，普通玻璃每格透射 0.9，染色玻璃 0.6，树叶 0.35，遮光玻璃 0。已知常见发光方块参与叠加，额外发光材质可用 `emission` 指定方块名到等级的映射。

| 参数 | 默认值 | 含义 |
|---|---:|---|
| min / max | 5 / 14 | 每个有效点的相对照度闭区间 |
| min_uniformity | 0.65 | 各平面最小照度除以平均照度的下限 |
| max_step | 5 | 水平相邻两格的最大亮度差 |
| symmetry_tolerance | 1e-7 | 每个父房间与子组团中有效对称点的最大差值 |
| heights | [2] | 相对地板的参考面高度 |
| budget | 128 | 整栋新增灯具总数上限 |
| level | 15 | 15 为悬挂灯笼，10 为灵魂灯笼，其余 1–14 为光源方块 |
| gain / beam_slope | 6 / 0.66 | 相对强度缩放、光束半径与高度的比值 |
| expand_mounts | false | 默认只使用清单中的 fixture_mount 精确位置 |

照度是对直接光的相对估计。没有 lux 标定，未建模日照、间接反射、着色器、动态开关或游戏原生光传播。光源等级遵循 0–15，叠加照度不截断。可按项目指定阈值，默认参数是本工具的设计选择。用整数两倍中心坐标处理半格中心，对应点为 `(x0+x1-x, y, z0+z1-z)`。只比较两侧都有效的点，审计列出配对数量与最大误差。

求解先联合增删中心对称灯位，再尝试单点修正。每次按全场重新打分，考虑跨区串光。搜索有预算，未通过表示本次未找到可行方案。失败时保留候选方案、审计和逐点照度，退出码为 2，不生成灯光补丁或成品。方案内的 `coverage.accepted` 标识是否可交付。有效点与候选灯、已有灯的乘积上限为 1600 万，候选最多 2400 个。

上游有时只声明一个通用灯位。如果它不靠顶板或数量不足，严格模式会拒绝。优先让建筑端补充正确的锚点。在明确允许相对锚点放置的工程中，可像 `examples/jiangnan-hall.json` 那样启用 `expand_mounts`，新增灯会引用最近的已声明锚点并记录偏移。这是 MAIdesign 的扩展，要求灯位逐点声明的下游应保持关闭。家具按 `furniture_zone` 和相对偏移布置。

## 配色、视线与陈设复核

普通房间按业态确定基底、主题、点缀和植被材质。程序从结构表面提取木种，计入室内最多两种同色温木材的预算，再把房间色板写入沉浸家具的元素材质。保留用户结构，超限时返回 SVoxel 调整。住宅、民宿、酒店、咖啡馆以暖灯和暖白为主。材质名估算明度，地面应比墙面沉稳，顶面应轻。如果无法识别方块明度，Dot 须结合内景图判断。暖色房间可辨识的纯白墙面超过四分之一或明显繁杂的基础表面超过五分之一会退回。明度和色温均为设计指标，实际显示依赖模组、材质包与光影。

### 如何填写内景的 color_grid

对普通房间独立内景图做 10×10 等面积采样，从左上角开始逐行观察每格中心所代表的材料。把 review.template.json 的 color_grid 填成 10 个长度为 10 的字符串，另存 review.json。B 对应低噪主基底，T 对应主题家具色，A 对应局部点缀。按图记录，不能根据目标数字反填。程序逐图强制检查 60 个 B、30 个 T 和 10 个 A。点缀格以共边相连为一组，须有 2 至 3 组，各组中心相距至少 3 个采样格。最多两种高饱和色相，限制杂色花束。点缀和植被用房间统一色板。色块分区是 Dot 看图后的语义记录，程序无法从图像自动辨别材质归属。过渡空间无需填写色块网格。

### 构图与装饰

- 以靠近组团中心的地毯组织使用面。普通房间逐一检查落地、台面、壁饰、顶面，边缘要有高、中、低三档轮廓。入口第一眼能看到组团焦点，两个门口之间须有能绕开视听核心的通路。没有实体门的开放区域由 Dot 复核第一视角、通行方向和视锥。
- 植物须同时有落地盆栽、桌面花器与有顶板支撑的垂藤。花色不超过两种。小品优先 1、3、5 件分组，错开高度。每件可陈设台面按占用面积保守估算至少留出 40%。禁止把小件扔到地面或跨组团寻找支撑。
- 启用 pokeblocks 时，起居、卧室、阅读、接待等适用板块放置 1 至 3 件普通尺寸玩偶。默认一件，摆在双格展示书桌上，正面朝活动区。按色板选用浅棕、绿或浅蓝色系。玩偶使用目标客户端模组的方块和实体标识。发布包不包含模组 JAR 或其贴图。
- 住宅的 PC 优先放书房或休息区。公共服务、研究所、宝可梦中心要有 PC 与治疗仪。设施旁需有花艺与地毯，操作面必须可达。未安装相应模组时须如实填写 quality.mods，不能靠修改声明绕过核心设施。
- 在 acceptance.aesthetics 中查看逐房色板、边缘高度、植物、玩偶、台面最小留白和入口检查。acceptance.visual_area_samples 保存各张内景的语义面积结果。图片必须按当前请求重新复核。

## 0.4.0 的全屋家具验收

**新增家具、地毯、壁饰和花艺使用 Immersive Furniture。玩偶采用 PokeBlocks 的原生方块。** 保留原建筑结构与原有物件。Cobblemon PC、治疗仪保留功能方块，顶灯由照度求解器单独处理。不能把原版床、台阶、木桶或其他家具模组混入新增家具。程序会拒绝关闭 immersive_media 的配置。必须使用新版启动器及同包的完整缓存，勿复用 0.2.0 的两款模型目录。

公开版的 35 款家具全部由 scripts/native_furniture.py 按沉浸家具原生模型格式生成。每件主实体包含模型数据。多格模型有对应占位块，地毯按低矮铺设物处理。柜门拉手、台面餐盘、书籍、花器和壁画等采用模型内部的小尺寸几何细节。没有通过实机交互测试的设计，只能按陈设理解，勿承诺原版睡眠、存取、烹饪等行为。

普通组团按可用地面格数 A 计算。下列数值为本版设计默认值，可在 src/furniture.rs 和 src/style.rs 查看。

| 项目 | 硬性要求 | 9×9 组团举例 |
|---|---|---|
| 落地主件 | 至少 max(4, 2 + A/22 向上取整) | 6 件 |
| 落地款式 | 60 格起至少 4 种，小空间至少 3 种 | 4 种 |
| 主件实际投影 | 30% 至 45%，通常以约 34% 为摆放目标 | 25 至 36 格 |
| 台面、壁饰合计 | 至少 A/55 向上取整 | 2 件 |
| 拥挤和空区 | 不可站立面积最多 45%，主通路以外不得留出完整的 5×5 空方阵 | 逐区核对 |

地毯、互动设施、灯具、占位块和桌面小物都不能增加落地主件数。柜子上放花瓶只算一件落地主件。板块间通道单独保留通行空间，最多 12% 阻塞。卧室、厨卫等有各自的必备组合。空间不足时调整分区和门窗，禁止用减少必备物件、把空房标成通道、降低阈值或手填验收记录的方式绕过。

交付时读取 .maidesign/accepted.json。acceptance.furniture_by_room 按房间列出实际嵌入的款式和数量，acceptance.zones 列出每个子组团的大件数、款式、实体投影、悬挂或台面件数和最大空方阵。immersive_entities 是全部新增主实体数，包含地毯及小物，proxy_blocks 单列。用楼层和房间图逐一核对，特别留意椅子朝向、门口、窗前、柜面、楼梯和服务操作位。

应用包已包含完整模型。自行编译时，在仓库根目录执行 `python scripts/native_furniture.py immersive_furniture/cache`，或将 MAIDESIGN_FURNITURE 指向同版本缓存。模型索引及校验值见 `src/collection.json`。发行脚本 `scripts/package.py` 只打包由公开代码生成的模型，不读取任何个人缓存。命令行参数见 `python scripts/package.py --help`。

## 底层分步调试

```sh
./maidesign interior --structure demo/structure --design examples/residential.json --out i
./maidesign lighting --structure demo/structure --design examples/residential.json --interior i --out l
./maidesign compose --structure demo/structure --design examples/residential.json --interior i --lighting l --out final
```

分步执行要使用相同参数。合成仅接受本工具可复现的方案和补丁。检测冲突时显示归属、操作索引和坐标。`verify` 复查一体化 `run` 或 `demo` 的结果。审计和补丁使用原始结构哈希。v1 顶层不允许扩展字段，版本与种子分别随房间 stamp、coverage.stamp 及补丁 preconditions 记录。

| 路径 | 内容 |
|---|---|
| interior/interior_plan.json | 楼层、房间、组团中心、家具归属、预留位置 |
| interior/interior.patch.json | 内饰写入 |
| interior/interior_audit.json | 单间动线、保护、碰撞和未分配功能 |
| lighting/lighting_plan.json | 灯具、挂点、分区与逐层照度指标 |
| lighting/illuminance.json | 逐点 x、y、z、相对照度 |
| lighting/lighting_audit.json | 超界点、相邻跳变、成对误差与候选数 |
| lighting/lighting.patch.json | 合格灯光写入 |
| final.schem、final_manifest.json、final_audit.json | 成品、摘要与合成结果 |

## 开发

使用 Rust 1.89 或更新版。运行 `cargo test --locked`、`cargo clippy --locked --all-targets -- -D warnings`、`cargo build --release --locked`。可选的独立校验脚本依赖 Ajv 8，运行 `node scripts/check-contract.cjs demo/structure demo/result`。依赖和程序来源见 [UPSTREAM.md](UPSTREAM.md)，原始契约见 [contract/CONTRACT.md](contract/CONTRACT.md)。
