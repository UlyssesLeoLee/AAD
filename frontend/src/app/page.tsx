import { redirect } from "next/navigation";

export const dynamic = "force-dynamic";

export default async function RootPage(): Promise<never> {
  redirect("/cad");
}
