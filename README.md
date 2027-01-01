# AAD — AI Auto Drafting 智能 CAD 自动制作系统

AAD（AI Auto Drafting）是一套面向机械二维工程图场景的 **AI 辅助出图、校审与归档系统**，支持把 **手画草图、设计图（PNG/BMP/PGM/JPEG/WebP）、矢量图纸（DXF / 矢量 PDF）、参数化文字描述** 转换为带 GB/T 图框、标题栏、尺寸标注、中心线与明细栏（BOM）的工程图，并输出可直接交付 CAXA 电子图板与 CAXA PLM / 企业 PDM 的数据包。

本项目直接构建在自有项目 **[Star](https://github.com/UlyssesLeoLee/Star)** 的工程治理内核之上（基线提交 `bc59b4d`，独立新仓库而非 fork），复用其 Project / Lane 管理、`domain-workflow` 状态机与审批守卫、`action-engine` 权限与幂等审计、`nema-codec`「文件即任务」规约以及 `domain-llm` 模型抽象，让 AI 出图过程 **可追踪、可审批、可返工、可审计**。

> **诚实性原则**：AAD 不会伪造 AI 识别结果、审批记录或后端连接状态。每张图纸的 `provenance` 与 `.nema` 侧车文件都记录真实的提供方名称（`heuristic-cv`、`vector-dxf-exact`、`pdf-vector-extract`、`structured-json-spec`、`parametric-nl-parser` 或视觉模型名）、源文件 SHA-256、置信度与处理假设。生产归档必须真实通过 Star `REVIEW → APPROVED` 审批门禁和 `action-engine` RBAC + 显式确认护栏。

---

## 核心能力

1. **多源图纸接入与识别**
   - 手画草图 / 扫描线稿（PNG、BMP、PGM）：本地离线 CV（Otsu 自适应阈值、形态学线段提取、Hough 直线投票与非极大抑制、圆周支持度检测），无需 API Key；可输入参考总长（mm）自动标定比例，或用提示词（如「外径 160」）标定。
   - 设计图 / 复杂线稿（JPEG、WebP 或高复杂照片）：接入 OpenAI 兼容多模态视觉模型（GPT-4o、Qwen-VL、GLM-4V、vLLM 本地模型等），输出结构化几何与尺寸。
   - 矢量资料：DXF（精确解析 LINE / CIRCLE / ARC / LWPOLYLINE / TEXT / MTEXT）与矢量 PDF（解析 FlateDecode 压缩流中的 `m/l/c/re` 路径指令），几何坐标零失真导入。
   - 参数化文字 / JSON 规格：中文自然语言尺寸描述（如「法兰盘 外径120 内孔40 四个直径10螺栓孔 厚20」）或结构化 JSON，直接驱动参数化零件模板（法兰盘、安装板、角支架、传动轴）。
2. **几何规整与工程图合成**
   - 标定缩放、横平竖直吸附、端点质心聚类合并、重复实体去重。
   - 自动推断水平 / 竖直 / 同心 / 重合几何约束，自动生成圆十字中心线。
   - 合成 GB/T 标准 A0–A4 图幅图框、分区、标题栏（图号 / 名称 / 材料 / 比例 / 单位 / 设计 / 校核 / 批准 / 阶段标记）、尺寸标注与明细栏 BOM。
   - 自动质量校核（轮廓闭合性、尺寸数量、图层完整性、关键参数与约束统计）并给出质量分与问题清单；质量不通过的图纸会被工作流打入 `BLOCKED`，不能绕过校审直接生产导出。
3. **Star 项目治理深度落地**
   - 5 条 Lane 泳道：`01-资料接入`、`02-AI重建与约束`、`03-智能标注与明细`、`04-人工校审与试制`、`05-出图归档与PLM`。
   - 8 状态工作流：`INTAKE → RECONSTRUCT → VERIFY → REVIEW → APPROVED → RELEASED`（另有 `REWORK`、`BLOCKED` 分支），其中 `RELEASED` 为终态。
   - `merge_gate = true` 项目策略：生产导出强制要求 `APPROVED` / `RELEASED` 状态、质量校核通过、操作角色具备 `Archive` 权限（`lead`/`owner`/`admin`）且前端/请求显式确认。
   - `.nema` 文件即任务：每次任务生成与修订 `.nema` 严格规约文件，前端使用 Star 原生 `taskViewFromStrictDocument` 实时解析 5W1H 与文件元数据，并记录每次审批、返工、导出的协作痕迹。
   - 幂等与审计：`IdempotencyStore` 防止重复导出（24h 内同幂等键直接回放结果 `replayed=true`），`AuditWriter` 记录管线运行、审批、返工和导出成功/失败事件。
   - 断点恢复：任务与原始资料落盘持久化，服务重启后自动重建 Star 工作流实例并恢复至原状态。
4. **v0.2 工程级增强（MAGOS 5-lane 并行交付，详见 [WBS-AAD-V02.md](docs/WBS-AAD-V02.md)）**
   - `cad-dimension`：GB/T 尺寸样式、基线/链式/坐标自动标注、极限偏差与 ISO/GB 配合偏差表（H7/g6 等）、形位公差框格（`[⊥|0.02|A]`）、表面粗糙度符号及标注实体合成。
   - `input-ingest` 增强：离线 SVG 矢量解析（`<line>/<circle>/<rect>/<path>/<polyline>/<polygon>`、viewBox 毫米归一化）、JPEG/WebP/BMP/PNG 离线灰度解码（无需视觉 Key）、DXF `TEXT`/`MTEXT` 尺寸/公差线索提取（仅写入诊断 notes，不伪造几何）。
   - `quality-check` 增强：自交折线、共线重叠、悬空端点、标题栏必填字段、冲突/过约束与重复尺寸检测；Warning 扣分采用有上限的单调函数，避免草图 CV 噪声压垮整体评分。
   - `cad-adapters`：CAXA `CAXA.Application` COM/VBS 脚本生成与转义、`CaxaImportPlan` 导入步骤、`PlmPropertyMapper`（`REVIEW→"S"`，`APPROVED/RELEASED→"C"`）与回执 SHA-256 校验；明确声明外部系统依赖边界，不假装已连通。
   - `/cad` 工作台：安全白名单 SVG 图层画布（不使用 `dangerouslySetInnerHTML`）、图层显隐、缩放/拖拽平移、原图—图纸对比滑块、任务筛选与 `.nema` 协作痕迹时间线，`merge_gate` 与确认护栏可见化。

---

## 架构与 Star 模块复用映射

```
┌──────────────────────────────────────────────────────────────────┐
│  Next.js 16 + React 19 前端工作台 (/cad, CadWorkbench)            │
│  文件上传 / 参数模板 / SVG 预览 / 原图对比 / .nema 5W1H / 审批导出 │
└───────────────────────────────┬──────────────────────────────────┘
                                │ 同源代理 /api/aad/* → 127.0.0.1:8787
┌───────────────────────────────▼──────────────────────────────────┐
│  aad-studio (Axum HTTP API + aad CLI)                             │
│  ┌──────────────┐ ┌────────────────┐ ┌────────────────────────┐  │
│  │ domain-cad   │ │ cad-engine     │ │ Star 治理内核          │  │
│  │ 图元/图层/   │ │ 接入/本地CV/   │ │ • domain-project       │  │
│  │ 图框/标题栏/ │ │ 视觉模型/规整/ │ │ • domain-workflow      │  │
│  │ BOM/SVG     │ │ 校核/多格式导出│ │ • action-engine        │  │
│  └──────────────┘ └───────┬────────┘ │ • nema-codec           │  │
│                          │          │ • domain-llm           │  │
│                          ▼          └────────────────────────┘  │
│                8 类交付物 (DXF/SVG/LSP/SCR/VBS/CSV/PLM/NEMA)      │
└──────────────────────────────────────────────────────────────────┘
```

| Star 复用 Crate | 在 AAD 中承担的真实职责 |
|---|---|
| `domain-project` | 创建「AAD 智能 CAD 自动制作中心」项目（`slug: aad-cad-ai`）、5 条 Lane、项目策略 `merge_gate=true` 与自定义工作流绑定 |
| `domain-workflow` | 8 状态 + 11 转换的制图审批状态机；`REVIEW→APPROVED` 与 `APPROVED→RELEASED` 强制 `Guard::RequireApproval`（要求 `project_admin` 角色，viewer/pm 调用会被真实拒绝 403） |
| `action-engine` | 生产/草稿导出的 RBAC 权限矩阵（`Archive` vs `Open`）、`require_confirm_or_die` 确认门禁、`IdempotencyStore` 幂等防重与 `AuditWriter` 审计日志 |
| `nema-codec` | 生成 strict-v1 规约 `.nema`（5W1H 域 + Field/Value 元数据域 + 审批/协作痕迹域 + BOM 明细域），构造时经 `format_strict_v1` 与 `parse_strict_v1` 双向无损回读校验 |
| `domain-llm` | 提供 `LlmProvider` trait；`cad-engine::vision::StarLlmDraftRefiner` 可包装任意 Star `LlmProvider`（如 `OpenAiProvider`）对图签/BOM 等元数据做文本精修 |

---

## 仓库结构

```text
crates/
  domain-cad/      # CAD 领域模型：实体、图层、约束、尺寸、标题栏、BOM、GB/T 图框合成、SVG 渲染
  cad-engine/      # 图转 CAD 引擎：DXF/PDF/SVG/栅格/参数化接入、本地 CV、视觉模型、几何规整、质量校核、导出
  cad-dimension/   # v0.2：GB/T 尺寸样式、公差配合、形位公差与粗糙度标注引擎
  cad-adapters/    # v0.2：CAXA COM/VBS 与 PLM/PDM 属性映射及回执校验契约
  aad-studio/      # 业务编排与交付：Star 项目管理/工作流/RBAC/审计集成、.nema 生成、Axum API、CLI
docs/
  WBS-AAD-V02.md                       # v0.2 WBS、MAGOS 5-lane 文件互斥规划与收敛方案
frontend/
  src/app/cad/                         # /cad 工作台页面（根路径 / 自动跳转至此）
  src/app/api/aad/[...path]/route.ts   # 同源代理（转发到 AAD_API_ORIGIN，默认 http://127.0.0.1:8787）
  src/components/cad/CadWorkbench.tsx  # 三栏 CAD 工作台 + 底部 Star Lane 泳道看板 + 图层画布/过滤/时间线
  src/lib/aad/                         # TypeScript 类型、API 客户端与视图/过滤纯函数
```

---

## 快速开始

> **Windows 磁盘提示**：若你的 C 盘空间有限，请确保 `TMP`/`TEMP`/`TMPDIR`、`CARGO_TARGET_DIR`（如放到其它大盘）和 npm cache 指向非系统盘。以下命令在 PowerShell 中执行；若使用 Git Bash，将 `$env:K="V"` 换成 `K=V` 前缀即可。

### 1. 启动后端服务（`aad serve`）

```powershell
# 在项目根目录，指定临时目录（可选，仅当系统盘空间紧张时）
$env:TMP = "F:/Temp"; $env:TEMP = "F:/Temp"; $env:TMPDIR = "F:/Temp"
$env:CARGO_TARGET_DIR = "F:/AAD/target"

# 编译并启动 HTTP 服务（默认监听 127.0.0.1:8787，数据目录默认 ./.aad-data）
cargo run --offline -p aad-studio --bin aad -- serve --bind 127.0.0.1:8787
```

也可以使用已编译好的二进制：`./target/debug/aad.exe serve --bind 127.0.0.1:8787 --data-dir .aad-data`。

后端启动后会自动初始化 Star 项目、Lane 和工作流，并在首次启动时内置两个真实种子任务（手画法兰盘草图 `AAD-SK-0001`、参数化安装板 `AAD-PM-0002`）。健康检查：`curl http://127.0.0.1:8787/api/aad/health`。

### 2. 启动前端工作台（`/cad`）

```powershell
cd frontend
$env:TMP = "F:/Temp"; $env:TEMP = "F:/Temp"; $env:TMPDIR = "F:/Temp"
npm install   # 或使用本地缓存：npm ci --prefer-offline
$env:AAD_API_ORIGIN = "http://127.0.0.1:8787"
npm run dev -- -p 3000
```

打开浏览器访问 **http://localhost:3000/cad**（访问根路径 `http://localhost:3000/` 也会自动 307 跳转到 `/cad`）。`/cad` 是独立工作台外壳，不依赖 Star 自身的 8081 后端登录；Star 其它内部管理页（`/inbox`、`/projects` 等）仍保持原有鉴权保护。

如果后端未启动，前端会显示琥珀色警示横幅并给出启动命令，不会展示伪造图纸。

### 3. 命令行一键端到端演示（无需前端/视觉 Key）

```powershell
cargo run --offline -p aad-studio --bin aad -- demo
```

该命令会在干净数据目录中跑两个真实任务的完整闭环：本地 CV / 参数化解析 → 质量校核 → `REVIEW → APPROVED` 审批 → `action-engine` `Archive` 护栏 → 导出到 `output/demo/<图号>/` 并回读校验 DXF 与 `.nema`。

### 4. 命令行单文件转换（`aad convert`）

```powershell
# 手画草图（本地离线 CV）+ 参考总长标定 120mm
cargo run --offline -p aad-studio --bin aad -- convert `
  --input my_sketch.png --provider heuristic --reference-target-mm 120 --drawing-no AAD-TEST-01

# 走完整生产导出（自动以 lead 角色审批 + 显式 --confirm 确认门禁）
cargo run --offline -p aad-studio --bin aad -- convert `
  --input flange.txt --provider heuristic --production --confirm --out output/my_part
```

---

## 配置多模态视觉模型（可选，增强照片/复杂图纸识别）

本地离线能力（CV、DXF/PDF 解析、参数化模板）**完全不需要任何 API Key**。若要识别 JPEG/WebP 照片或复杂手画图，配置 OpenAI 兼容接口环境变量后重启 `aad serve`，在界面提供方选择 `openai` 或 `auto`（`auto` 在检测到 `AAD_VISION_API_KEY` 时自动启用视觉模型）：

| 环境变量 | 必填 | 默认值 | 说明 |
|---|---|---|---|
| `AAD_VISION_API_KEY` | 是（启用视觉模型时） | 无 | 视觉模型 API Key，请勿提交到仓库 |
| `AAD_VISION_BASE_URL` | 否 | `https://api.openai.com/v1` | OpenAI 兼容 Chat Completions 根地址 |
| `AAD_VISION_MODEL` | 否 | `gpt-4o-mini` | 模型名 |

常见兼容端点示例：

```powershell
# OpenAI GPT-4o
$env:AAD_VISION_API_KEY = "sk-..."
$env:AAD_VISION_MODEL = "gpt-4o"

# 阿里云 DashScope 通义千问 Qwen-VL（OpenAI 兼容模式）
$env:AAD_VISION_API_KEY = "sk-..."
$env:AAD_VISION_BASE_URL = "https://dashscope.aliyuncs.com/compatible-mode/v1"
$env:AAD_VISION_MODEL = "qwen-vl-max"

# 智谱 GLM-4V
$env:AAD_VISION_API_KEY = "..."
$env:AAD_VISION_BASE_URL = "https://open.bigmodel.cn/api/paas/v4"
$env:AAD_VISION_MODEL = "glm-4v-flash"
```

**能力边界说明**：离线 CV 采用几何投票检测直线和圆，适合线条清晰的零件线稿与手画轮廓；它不承诺精确识读复杂手写汉字尺寸——因此前端提供「标定总长（mm）」与「参数化提示」修正比例，且所有 CV 结果置信度（默认 0.68）与假设都会如实写入 `provenance` 并要求人工校审。多模态视觉模型识别精度取决于所选模型，正式投产前同样必须经过人工校审。

---

## 交付物与 CAXA 电子图板 / PLM 对接

每个任务可导出 **8 类文件**（位于 `<data-dir>/exports/<job_id>/` 或 `output/demo/<图号>/`）：

| 文件后缀 | 用途 |
|---|---|
| `<图号>.dxf` | **主推交换格式**。ASCII DXF（AC1015，单位 mm），保留图层、线型、中文（`\U+XXXX`）与符号（`%%c`/`%%p`）转义 |
| `<图号>.svg` | 白底矢量工程预览图，用于网页浏览、报告或打印核对 |
| `<图号>_autocad.lsp` | AutoLISP 自动绘制脚本（`entmake`，ARC 角度已转换为弧度） |
| `<图号>_autocad.scr` | AutoCAD 命令脚本（`_` 国际命令前缀，避免语言版本差异） |
| `<图号>_caxa.vbs` | CAXA 电子图板 COM 自动化脚本（`GetObject(, "CAXA.Application")`） |
| `<图号>_BOM.csv` | 明细栏（BOM）表，UTF-8，含序号、代号、名称、数量、材料、备注 |
| `<图号>_PLM.json` | PDM/PLM 属性回填清单 + BOM + 集成步骤说明 + 溯源信息 |
| `<图号>.nema` | Star strict-v1「文件即任务」规约侧车，记录全生命周期协作痕迹 |

### 数码大方 CAXA 电子图板：三种落地方式

1. **方式一：直接打开 DXF（最简单、保真度最高，推荐日常首选）**
   - 打开 CAXA 电子图板 → `文件` → `打开` → 选择 `<图号>.dxf`。
   - 核对 GB/T A3/A4 图幅、标题栏与图层线型（粗实线、细实线、中心线、虚线），按需另存为原生 `.exb`。
2. **方式二：VBS COM 脚本自动绘制（适合批量进空白模板图）**
   - 启动 CAXA 电子图板并新建基于标准模板的图纸，然后运行：
     ```powershell
     cscript "F:\path\to\AAD-PM-0002_caxa.vbs"
     ```
   - 或在 CAXA `工具` → `宏 / 脚本编辑器` 中运行。脚本通过 `CAXA.Application` COM 接口调用 `AddLine` / `AddCircle` 等绘制几何；若本机未注册 CAXA COM 组件，脚本会明确报错退出，不会静默伪造成功。
   - 注：脚本主要负责几何实体；带完整中文标题栏/图框/样式的成套图纸优先用方式一导入 DXF。
3. **方式三：ObjectCRX C++ 深度二次开发（企业级深度集成）**
   - 从数码大方官方渠道（CAXA 开放平台/服务商）获取与贵司 CAXA 电子图板版本严格匹配的 **ObjectCRX（CRX）C++ SDK** 及文档，开发 `.crx` 插件加载到电子图板中。
   - 适合做：自定义实体转换、自动套用企业自定义标题栏模板、图面检查、批量打印与电子签名。

### CAXA PLM / PDM 属性回填与 API 获取

`<图号>_PLM.json` 中的 `pdm_properties` 已按 CAXA / 国标本位属性字段命名，方便 PDM 集成组件或自研适配器直接映射回填：

```json
{
  "图号": "AAD-PM-0002",
  "名称": "参数化安装板",
  "材料标记": "45钢",
  "比例": "1:1",
  "单位名称": "Ulysses Engineering",
  "阶段标记": "C",
  "设计": "AAD-Agent",
  "校核": "",
  "批准": "",
  "张数": 1,
  "张次": 1
}
```

- **阶段标记规则**：`REVIEW` 校审阶段为 `"S"`；`APPROVED` 与 `RELEASED` 阶段为 `"C"`（生产归档件）。
- **CAXA PLM / PDM API 如何获取**：
  1. **确认贵司部署形态**：CAXA PLM 协作平台（CAXA PLM PDM / CAXA PDM 协同管理 / 图文档管理）各版本接口形态不同，常见为 C#/.NET 组件 API（PDM API DLL）、WebService (SOAP) 或新版本 REST 接口，且接口绑定企业授权（License）。
  2. **联系数码大方官方或实施服务商**：提供贵司 PLM 版本号与加密锁（狗）编号，索取《CAXA PDM / PLM 二次开发接口手册》与接口 SDK 包（含示例工程、接口 DLL 与测试环境地址）。
  3. **对接路径**：在贵司 PLM 服务侧写一层薄适配器，读取 AAD 导出的 `<图号>_PLM.json`（图号、名称、材料标记、阶段标记、BOM 明细）与 `<图号>.dxf` / `.exb` 文件，调用 PDM 接口完成「新建/更新物料 → 写入标题栏属性 → 挂接图纸文档与 BOM 结构 → 走签审流程」。由于不同企业的 PDM 实例接口与字段编码规则不同，AAD 本体不内置臆造的 REST 地址，而是提供标准化字段清单供贵司实例精准适配。

---

## 工作台操作与权限角色说明

在 `/cad` 右侧「Star 工作流与审批门禁」面板中可切换当前操作角色：

| 前端角色 | Star 工作流角色映射 | `action-engine` 角色 | 审批 `REVIEW→APPROVED` | 生产归档导出 `Archive` |
|---|---|---|---|---|
| `lead` 设计负责人 | 含 `project_admin` | `Lead` | ✅ 允许 | ✅ 允许（仍需勾选确认） |
| `owner` 负责人 | 含 `project_admin` | `Owner` | ✅ 允许 | ✅ 允许（仍需勾选确认） |
| `pm` 项目经理 | 不含 `project_admin` | `PM` | ❌ Star Guard 拒绝（403） | ❌ RBAC 拒绝（403） |
| `viewer` 只读人员 | 不含 `project_admin` | `Viewer` | ❌ Star Guard 拒绝（403） | ❌ RBAC 拒绝（403） |

此外：
- **退回并自动返工**：在 `REVIEW` / `APPROVED` 状态填写退回原因（如修改尺寸、调整材料），任务进入 `REWORK` 并自动合并提示重跑识别管线，再经 `VERIFY` 回到 `REVIEW` 或 `BLOCKED`，每次痕迹写入 `.nema`。
- **正式归档为 `RELEASED`**：`APPROVED` 后可进一步归档到终态 `RELEASED`，终态不可再迁出（INV-WF-04）。

---

## HTTP API 一览

所有接口前缀为 `/api/aad`（前端通过 `/api/aad/*` 同源代理访问）：

| 方法 | 路径 | 说明 |
|---|---|---|
| GET | `/health` | 服务存活检查 |
| GET | `/workspace` | Star 项目、Policy（`merge_gate`）、Lane、工作流定义、任务摘要、最近审计记录与视觉模型配置状态 |
| GET / POST | `/jobs` | 任务列表 / 创建并运行识别管线（支持 `filename + content_base64` 或 `filename + text`，`options.provider` 等） |
| GET | `/jobs/{id}` | 完整任务详情（含 `drawing`、`quality`、`bundle`、`nema_source`、`nema_ast`、`traces`） |
| POST | `/jobs/{id}/approve` | 审批通过（`{ role, comment }` → Star `REVIEW→APPROVED`） |
| POST | `/jobs/{id}/release` | 正式归档（`{ role, comment }` → `APPROVED→RELEASED`） |
| POST | `/jobs/{id}/rework` | 退回返工（`{ role, reason }` → 重跑管线） |
| POST | `/jobs/{id}/export` | 导出（`{ role, production, confirm, idempotency_key }`） |
| GET | `/jobs/{id}/file/{kind}` | 下载交付物，`kind` ∈ `dxf / svg / lsp / scr / vbs / csv / plm / nema` |
| POST | `/demo` | 一键生成演示任务（`{ kind, provider }`） |

---

## 测试与验证

```powershell
$env:TMP = "F:/Temp"; $env:TEMP = "F:/Temp"; $env:TMPDIR = "F:/Temp"
$env:CARGO_TARGET_DIR = "F:/AAD/target"

# Rust：70 个测试全绿（domain-cad 3 + cad-engine 35 + cad-dimension 14 + cad-adapters 15 + aad-studio 3）
cargo test --offline -p domain-cad -p cad-engine -p cad-dimension -p cad-adapters -p aad-studio

# 前端：类型检查 + 工作台/导航/鉴权/重定向测试（99 项）
cd frontend
npm run typecheck
npx vitest run src/lib/aad/__tests__ src/lib/nav src/lib/auth.test.ts src/lib/__tests__/authCookieAndTargets.test.ts e2e/redirects.spec.ts
```

---

## 工程责任与版权说明

- **工程责任边界**：AAD 输出的是辅助设计初稿与校审工作流载体，不构成可直接投产的最终工程授权。尺寸公差、形位公差、材料热处理、强度校核及国家/行业标准符合性必须由具备资质的机械工程师最终审核确认后方可投产。
- **代码来源与版权**：本仓库以 `UlyssesLeoLee/Star`（commit `bc59b4d`）为基座复用其领域 crate、前端组件与工程配置，Star 基线版权归属 Ulysses Leo Lee。遵循原项目 [LICENSE](LICENSE)（No License / All Rights Reserved，保留所有权利）与 [NOTICE.md](NOTICE.md)（第三方依赖许可证归属清单）。
