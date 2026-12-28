export class ApiError extends Error {
  constructor(
    public status: number,
    public code: string,
  ) {
    super(code);
  }
}
export function url(
  path: string,
  params?: Record<string, string | number>,
): URL {
  const result = new URL(path.replace(/^\//, ""), document.baseURI);
  if (params)
    for (const [k, v] of Object.entries(params))
      result.searchParams.set(k, String(v));
  return result;
}
export async function request(
  path: string,
  options: RequestInit = {},
  params?: Record<string, string | number>,
): Promise<Response> {
  const headers = new Headers(options.headers);
  if (options.method && options.method !== "GET")
    headers.set("X-Home-Monitor-Request", "1");
  const response = await fetch(url(path, params), {
    ...options,
    headers,
    cache: "no-store",
    credentials: "same-origin",
    signal: options.signal || AbortSignal.timeout(60000),
  });
  if (!response.ok) {
    let code = String(response.status);
    try {
      const data = await response.json();
      code = data.error || data.code || code;
    } catch {}
    throw new ApiError(response.status, code);
  }
  return response;
}
export async function get<T>(
  path: string,
  params?: Record<string, string | number>,
): Promise<T> {
  return (await request(path, {}, params)).json() as Promise<T>;
}
export async function send<T>(
  path: string,
  body: unknown,
  method = "POST",
  params?: Record<string, string | number>,
): Promise<T> {
  return (
    await request(
      path,
      {
        method,
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(body),
      },
      params,
    )
  ).json() as Promise<T>;
}
export const wsUrl = (
  path: string,
  params?: Record<string, string | number>,
) => {
  const target = url(path, params);
  target.protocol = target.protocol === "https:" ? "wss:" : "ws:";
  return target.toString();
};
