import { NextRequest, NextResponse } from "next/server";

export const dynamic = "force-dynamic";

type RouteContext = { params: Promise<{ path: string[] }> };

function backendOrigin(): string {
  return (process.env.AAD_API_ORIGIN ?? "http://127.0.0.1:8787").replace(/\/+$/, "");
}

async function proxyAad(request: NextRequest, context: RouteContext): Promise<Response> {
  const { path } = await context.params;
  const cleanPath = path.map((seg) => encodeURIComponent(seg)).join("/");
  const search = request.nextUrl.search || "";
  const target = `${backendOrigin()}/api/aad/${cleanPath}${search}`;

  const method = request.method.toUpperCase();
  const body = method === "GET" || method === "HEAD" ? undefined : await request.arrayBuffer();
  try {
    const upstream = await fetch(target, {
      method,
      body,
      headers: {
        "content-type": request.headers.get("content-type") ?? "application/json",
        accept: request.headers.get("accept") ?? "application/json",
      },
      cache: "no-store",
    });
    const payload = await upstream.arrayBuffer();
    const headers = new Headers();
    headers.set("content-type", upstream.headers.get("content-type") ?? "application/json");
    const disposition = upstream.headers.get("content-disposition");
    if (disposition) headers.set("content-disposition", disposition);
    return new NextResponse(payload, { status: upstream.status, headers });
  } catch {
    return NextResponse.json(
      {
        ok: false,
        error: {
          code: "AAD_BACKEND_UNREACHABLE",
          message: `未连接到 AAD Studio 后端（${backendOrigin()}）。请先运行: cargo run -p aad-studio --bin aad -- serve`,
        },
      },
      { status: 502 },
    );
  }
}

export async function GET(request: NextRequest, context: RouteContext) {
  return proxyAad(request, context);
}

export async function POST(request: NextRequest, context: RouteContext) {
  return proxyAad(request, context);
}
