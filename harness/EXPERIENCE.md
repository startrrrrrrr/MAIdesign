# 跨任务经验库

仅在新修错、新业态首通或真实提分时录入。下面唯一的 JSON 数组是运行时数据，初始为空。禁止写入推测、对话、完整审计、用户身份和本地路径。每次任务最多新增两条，活跃上限 24 条，含弃用记录最多 32 条。

每条记录使用 id、reason、scope、symptom、minimal_edit、evidence、target_component、status。scope 含 building_type（规范英文名）、scale（small、medium、large、complex 或 all）和 stage。target_component 限技能卡名、tool_guide 或 workflow。归纳具体可核查的位置、现象和一个最小改动。完整字段和维护命令见 EVOLVE_PROTOCOL.md。

probation 仅供复验。两次独立任务在相同业态下分别取得可追溯的正向证据后，人工升格 verified。复制任务、重跑同一结构和 B/C 不算新任务。回归立即标 deprecated，撤回相应修改并重验。只有 verified 可进入 brief。

```json
[]
```
