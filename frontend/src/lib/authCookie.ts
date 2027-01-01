/*
@cypher schema=1 source_sha256=97da2e46425c24fc853d305b0babbab8f194d8b3fe8882b76b0a92eb191b8f6e
MERGE (self:File {path:"frontend/src/lib/authCookie.ts"})
MERGE (pub:Symbol {id:"frontend/src/lib/authCookie.ts::isPublicAuthPath",kind:"function"})
MERGE (exp:Symbol {id:"frontend/src/lib/authCookie.ts::hasValidSessionExp",kind:"function"})
MERGE (self)-[:DEFINES]->(pub)
MERGE (self)-[:DEFINES]->(exp)
@endcypher
*/

export const SESSION_EXP_COOKIE = "star_auth_exp";

const PUBLIC_PREFIXES = ["/login", "/invitations", "/offline", "/cad"] as const;

export function isPublicAuthPath(pathname: string | null | undefined): boolean {
  if (!pathname) return false;
  // AAD 根路径公开，由 app/page.tsx 重定向到 /cad 工作台；其余 Star 内部路径仍需登录。
  if (pathname === "/") return true;
  return PUBLIC_PREFIXES.some(
    (prefix) => pathname === prefix || pathname.startsWith(`${prefix}/`),
  );
}

export function hasValidSessionExp(
  rawExp: string | undefined | null,
  nowMs = Date.now(),
): boolean {
  if (!rawExp) return false;
  const expMs = Number(rawExp);
  return Number.isFinite(expMs) && expMs > nowMs;
}
