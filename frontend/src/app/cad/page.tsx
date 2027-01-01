import type { Metadata } from "next";
import { CadWorkbench } from "@/components/cad/CadWorkbench";

export const metadata: Metadata = {
  title: "AAD CAD 自动制图工作台 — AI Auto Drafting",
  description: "设计图与手画图转 CAD，复用 Star 项目管理、Lane、工作流审批、Action 门禁与 .nema 规约",
};

export default function CadStudioPage() {
  return <CadWorkbench />;
}
