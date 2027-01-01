//! Concise Chinese integration instructions returned as static documentation data.

/// Concise Chinese integration instructions covering CAXA COM, DXF→EXB,
/// PLM field mapping and the official SDK acquisition boundary.
pub fn adapter_contract_markdown() -> &'static str {
    r#"# AAD CAXA / PLM 交付适配契约

> 本 crate 仅提供确定性脚本/属性映射生成器与校验器，**不连接 CAXA、不连接 PLM 服务器**，也不声称已获得数码大方官方 SDK 授权。

## 1. 推荐路径：DXF → EXB（保真度最高）
1. AAD 离线导出 `<图号>.dxf`（AC1015、mm、`\U+XXXX` 中文转义）与 `<图号>_PLM.json`。
2. CAXA 电子图板：`文件 → 打开` 选择该 DXF，核对 GB/T 图幅、标题栏与图层线型。
3. 人工核对后另存为 CAXA 原生 `.exb`，按需套用企业标题栏模板并归档 PDF。

## 2. 可选路径：VBScript COM 自动绘制
`CaxaVbsAdapter::generate_vbs` 生成 `GetObject(, "CAXA.Application")` 脚本，调用 `doc.AddLine` / `doc.AddCircle` 绘制 Line、Circle 及 Polyline/Arc 折线近似；Text 与完整图框/中文标注保留在同名 DXF。
在已安装并注册 CAXA COM 组件的授权主机上用 `cscript <图号>_caxa.vbs` 或 CAXA 宏编辑器执行；未注册组件时脚本明确报错退出，不伪造成功。

## 3. PLM 属性映射与回执
`PlmPropertyMapper` 将 Star 工作流状态映射为 `pdm_properties` 中文键（图号、名称、材料标记、比例、重量、单位名称、设计、校核、批准、张数、张次、阶段标记）与 `bom` 明细：
- `REVIEW` → 阶段标记 `"S"`；`APPROVED` / `RELEASED` → `"C"`；其余状态拒绝。
- `validate_payload` 校验必填字段、张次/张数、比例、重量、BOM 数量与阶段标记合法性。
- `parse_receipt` 校验企业侧回执 JSON（`drawing_no`、`sha256`、`exported_at`、`stage_marker`）与 64 位十六进制 SHA-256 格式。

## 4. 官方 SDK 获取边界
ObjectCRX (CRX) C++ 二次开发包与各企业 CAXA PDM/PLM 接口（.NET 组件 / WebService / REST）因版本、部署形态与加密锁授权而异，须联系数码大方官方或实施服务商索取对应版本 SDK 与《CAXA PDM/PLM 二次开发接口手册》。AAD 不臆造服务端点、不内置电子签名实现，仅提供标准字段清单供企业侧薄适配器对接。
"#
}
