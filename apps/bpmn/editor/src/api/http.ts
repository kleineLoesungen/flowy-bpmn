/** Shared HTTP handling for the flowy APIs behind the gateway (session cookie). */

/** An error answer of an API, or `network` if the server could not be reached. */
export class ApiError extends Error {
  constructor(
    readonly status: number,
    readonly code: string,
    message: string,
    readonly details: unknown = undefined,
  ) {
    super(message);
    this.name = 'ApiError';
  }
}

interface ErrorBody {
  error?: string;
  message?: string;
  details?: unknown;
}

export async function request(url: string, init: RequestInit = {}): Promise<Response> {
  let response: Response;
  try {
    response = await fetch(url, { credentials: 'same-origin', ...init });
  } catch (reason) {
    throw new ApiError(0, 'network', String(reason));
  }
  if (response.status === 401) {
    // The session expired: reloading lets the gateway send the user to the login.
    window.location.reload();
  }
  if (!response.ok) {
    const body = (await response.json().catch(() => ({}))) as ErrorBody;
    throw new ApiError(
      response.status,
      body.error ?? 'unknown',
      body.message ?? response.statusText,
      body.details,
    );
  }
  return response;
}

export async function json<T>(url: string, init?: RequestInit): Promise<T> {
  const response = await request(url, init);
  return (await response.json()) as T;
}

export const jsonBody = (body: unknown): RequestInit => ({
  body: JSON.stringify(body),
  headers: { 'Content-Type': 'application/json' },
});
