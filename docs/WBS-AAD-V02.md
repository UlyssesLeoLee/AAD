# AAD v0.2 工作分解结构（WBS）与 MAGOS 并行开发方案

> 基线：`9493233`（AAD v0.1 MVP）｜集成分支：`dev`｜编排器：**MAGOS Multi-Agent Git Orchestrator v1.1.7**（`magos_guard.py`）
> 原则：先规划后建分支（plan-before-create）、lane 文件清单两两互斥、共享文件由协调者单点修改、所有验收离线可复现、禁止伪造识别/后端状态。

## 1. 目标与范围

把 AAD v0.1 的可用 MVP 升级为工程级可交付版本，补齐 5 个真实能力缺口：工程尺寸与公差标注、更多离线输入格式、几何/工程校核规则、CAXA/PLM 交付适配契约、工作台协同体验。全部功能可在无视觉 Key、无 CAXA 安装、无 PLM 服务器的离线环境下构建与测试；外部系统仅提供真实适配接口与可验证的脚本/属性映射，不假装连通。

## 2. WBS（工作分解结构）

| 编号 | 工作包 | 交付内容 | 负责 | 验收 |
|---|---|---|---|---|
| 1.0 | 规划与治理 | WBS 文档、MAGOS set-plan 登记、5 条 lane worktree、收敛与发布 | 协调者 | `set-plan --dry-run` 证明互斥；全部 lane 回归通过 |
| 1.1 | 需求与文件互斥分解 | 本文 R1–R6、lane 清单、共享文件归属 | 协调者 | MAGOS `INVALID_SPEC`/`CONFLICT` 零错误 |
| 1.2 | 分支与脚手架 | `dev` 分支、两个新 crate 的 workspace 预注册与最小骨架 | 协调者 | `cargo metadata --offline` 通过 |
| 1.3 | 收敛与全量验证 | 集成分支合并、workspace 检查、全量测试、CLI demo、推送 main | 协调者 | Rust + 前端测试全绿，无冲突遗留 |
| 2.0 | **R1 工程尺寸与公差标注引擎** | 新 crate `cad-dimension` | lane `dim-tolerance` | ≥8 单元测试 |
| 2.1 | GB/T 标注样式 | 箭头、尺寸界线、基线/链式/坐标标注生成，输出 `domain_cad` 兼容实体与尺寸 | lane `dim-tolerance` | 几何位置/文字断言 |
| 2.2 | 公差与配合 | 极限偏差、`±`、H7/g6 配合、形位公差框格、表面粗糙度符号 | lane `dim-tolerance` | 格式化与序列化断言 |
| 3.0 | **R2 多格式资料离线接入** | `cad-engine` 输入层增强 | lane `input-ingest` | ≥8 单元测试 |
| 3.1 | SVG 矢量导入 | `<path>`（M/L/H/V/C/Z 子集）、`<line>`、`<circle>`、`<rect>` 解析为 `Entity` | lane `input-ingest` | SVG→DXF 往返断言 |
| 3.2 | 栅格照片解码 | JPEG / WebP / BMP / PNG 统一转灰度 `RasterImage`（`image` crate 离线缓存已具备） | lane `input-ingest` | 合成图解码与 CV 管线断言 |
| 3.3 | DXF 文字尺寸注记 | 提取 `TEXT`/`MTEXT` 中的尺寸与公差线索，写入 `ingest_notes` | lane `input-ingest` | 样例 DXF 注记断言 |
| 4.0 | **R3 工程几何与图面校核** | `cad-engine` 校核与规整增强 | lane `quality-check` | ≥8 单元测试 |
| 4.1 | 几何缺陷检测 | 线段自交/重叠、悬空端点、重复同心圆、图幅越界、标题栏必填字段 | lane `quality-check` | 构造缺陷样例触发对应 `code` |
| 4.2 | 约束与尺寸链校核 | 冲突约束、过约束、重复尺寸检测 | lane `quality-check` | 校核报告分级正确 |
| 4.3 | 兼容性 | 不破坏现有 `verify_drawing` 签名及 v0.1 全部 17 项测试语义 | lane `quality-check` | `cargo test -p cad-engine` 全绿 |
| 5.0 | **R4 CAXA / PLM 交付适配器** | 新 crate `cad-adapters` | lane `caxa-plm-adapter` | ≥8 单元测试 |
| 5.1 | CAXA 桥接契约 | `CaxaBridge` trait、COM/VBS 脚本参数校验与生成，声明外部依赖边界 | lane `caxa-plm-adapter` | 脚本内容与转义断言 |
| 5.2 | PLM 属性映射 | 阶段标记 `S`/`C`、图号/材料/比例/设计批准/BOM 字段映射与回执校验 | lane `caxa-plm-adapter` | 字段完备性与非法值拒绝断言 |
| 6.0 | **R5 /cad 工作台协同增强** | 前端 CAD 工作台 | lane `workbench-ux` | `typecheck` + Vitest 全绿 |
| 6.1 | 图面交互 | 图层显隐开关、SVG 缩放/平移、原图—图纸对比滑块 | lane `workbench-ux` | 组件/工具函数测试 |
| 6.2 | 任务与痕迹 | 批量筛选与状态分组、`.nema` 协作痕迹时间线、导出确认护栏可见化 | lane `workbench-ux` | 工具函数与渲染断言 |

## 3. MAGOS 并行开发方案

### 3.1 Set 与 Lane 清单

- **Set**：`aad-v02`｜**Target / Base**：`dev`（`9493233` + 协调者脚手架提交）
- **集成分支**：`agent/aad-v02/integration`
- **Worktree 根目录**：`F:/`（与各 lane 目录同级，禁止嵌套）

| Lane | 分支 | Worktree | 独占路径（manifest） | 依赖 | 需求 |
|---|---|---|---|---|---|
| `dim-tolerance` | `agent/aad-v02/dim-tolerance` | `F:/AAD-aad-v02-dim-tolerance` | `crates/cad-dimension/**` | — | R1 |
| `input-ingest` | `agent/aad-v02/input-ingest` | `F:/AAD-aad-v02-input-ingest` | `crates/cad-engine/Cargo.toml`, `crates/cad-engine/src/ingest.rs`, `crates/cad-engine/src/cv.rs`, `crates/cad-engine/tests/ingest_roundtrip.rs` | — | R2 |
| `quality-check` | `agent/aad-v02/quality-check` | `F:/AAD-aad-v02-quality-check` | `crates/cad-engine/src/verify.rs`, `crates/cad-engine/src/regularize.rs`, `crates/cad-engine/tests/quality_rules.rs` | — | R3 |
| `caxa-plm-adapter` | `agent/aad-v02/caxa-plm-adapter` | `F:/AAD-aad-v02-caxa-plm-adapter` | `crates/cad-adapters/**` | — | R4 |
| `workbench-ux` | `agent/aad-v02/workbench-ux` | `F:/AAD-aad-v02-workbench-ux` | `frontend/src/components/cad/**`, `frontend/src/lib/aad/**`, `frontend/src/app/cad/**` | — | R5 |

### 3.2 共享文件归属（协调者单点修改，全部 lane 清单排除）

| 路径 | Owner |
|---|---|
| `Cargo.toml`（workspace members） | 协调者（已在脚手架阶段预注册，lane 无需改） |
| `docs/WBS-AAD-V02.md`、`README.md` | 协调者 |
| `crates/cad-engine/src/lib.rs` | 协调者（无新增模块，lane 仅改已声明模块） |
| `frontend/package.json`、`frontend/package-lock.json` | 协调者（lane 不新增前端依赖） |

### 3.3 并行与收敛顺序

1. `magos_guard.py set-plan --set aad-v02 --target dev --spec <spec>` 登记（串行，先 `--dry-run` 验互斥）。
2. 每条 lane 单独执行 `git worktree add <worktree> -b agent/aad-v02/<id> dev`（字面分支名，禁止循环变量）。
3. 5 个子代理并发驻留各自 worktree 开发（不 push、不改共享文件、不跨 lane）。
4. 顺序 `git merge --no-ff agent/aad-v02/<id>` 到 `agent/aad-v02/integration`，用 `set-update` 记录每个 lane 的 head/state；冲突即中止，不使用 ours/theirs。
5. 集成分支跑 `cargo test --offline -p domain-cad -p cad-engine -p aad-studio -p cad-dimension -p cad-adapters`、前端 `typecheck` 与 Vitest、`aad demo` 端到端；通过后 `git merge --ff-only` 到 `dev` 与 `main`，`set-release` 退休，`git push origin main`。

### 3.4 关键风险与对策

- **C 盘空间**：所有 cargo/npm 临时目录与 target 指向 F/E 盘（`TMP/TEMP/TMPDIR=F:/Temp`、`npm_config_cache=E:/DevCache/npm-cache`）；每条 lane 使用独立 `CARGO_TARGET_DIR=F:/Temp/aad-v02-target-<lane>`，避免共享 target 的 Windows 文件锁争用，也不在 worktree 内产生未跟踪编译产物。
- **离线依赖**：仅允许使用 `E:/DevCache/cargo` 已有 crate；新增依赖前先 `cargo check --offline` 验证。
- **严格 lint**：workspace `unsafe_code=forbid`、`missing_docs=deny`、`unreachable_pub=deny`、`rust_2018_idioms=deny`，所有 `pub` 项含文档注释。
- **语义耦合**：`input-ingest` 与 `quality-check` 同属 `cad-engine` 但文件互斥；集成时须跑完整 `cad-engine` 测试而非仅单模块。
- **回滚**：`dev` 与 `main` 分离；集成失败只影响 `agent/aad-v02/integration`，可按 lane 粒度回退合并提交。
