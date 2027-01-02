# MAIdesign 家具数据

这批数据保留了 MAIdesign v0.9.9 的自制家具、测量记录和选材标注。自有数据采用仓库根目录的[《MAIdesign 非商业共享许可协议》第 1.0 版](../LICENSE)。

## 数据对照

| 文件 | 内容 | 关联方式 |
| --- | --- | --- |
| [collection.json](collection.json) | 141 款自制家具的尺寸、边界、可见高度、摆放层及原始模型摘要 | 按家具标识查找，例如 `alcove_shower` |
| [geometry.json](geometry.json) | 141 款家具的 2,530 个实体部件与 15 个坐姿标记，含坐标和材质标识 | 与 `collection.json` 使用相同标识 |
| [scenes.json](scenes.json) | 144 项中文名称、适用场景及支撑关系 | 141 款家具，加上 `pc`、`healer`、`doll` |
| [profiles.json](profiles.json) | 144 项风格、用途、场景、暖度和置信度评分 | 与 `scenes.json` 使用相同标识 |
| [doll_profiles.json](doll_profiles.json) | 3 款玩偶各自的评分 | 按模组物件 ID 查找，共用 `doll` 的场景记录 |
| [placement.json](placement.json) | 144 项中文摆放说明、55 类选材建议、17 个场景名称和 5 件模组物件的占位 | `items` 使用家具标识，`devices` 使用模组物件 ID |

## 尺寸与部件

坐标按 X、Y、Z 排列，Y 为高度。每格为 16 像素。`size` 是占用格数，`bounds` 的两端都计入范围。`height_px` 是实体部件最高点向上取整后的像素高度。`surface_px2` 是台面物品水平包围矩形的面积，单位为平方像素，向上取整。模组物件的 `size` 记录旧版使用的占位格数。

`geometry.json` 中的 `Elements` 保留部件原有顺序。`From` 和 `To` 是局部像素坐标。`element` 表示实体部件，`player_pose` 仅标示坐姿位置。

`collection.json` 的 `sha256` 对应原始未压缩的 NBT 字节。模型使用大端序和空名称的根复合标签，复合标签按文件内字段顺序写入。`ToggleLight` 与 `ToggleWithRightClick` 为 Byte，其余整数为 Int，带小数点的数值为 Float，空列表的元素类型为 End。

## 来源与范围

家具尺寸和选材标注由 MAIdesign 团队整理。游戏材质名、模组物件 ID 和名称用于标识对应内容，相关第三方材料仍适用各自的条款。本目录不含游戏贴图、模组程序或社区模型文件。

旧版另用的社区目录快照 `library-0.9.7.json.gz` 含 20,966 条元数据，保存在仓库外。其内容与 v0.9.9 发布包中的 `library-index.json.gz` 一致，SHA-256 为 `67939699d5e3b51989854f235bd08b9a666458f8f84c3ed4817a0374bf77d87b`。
