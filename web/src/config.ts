const env = import.meta.env;

export type AuthMode = "dev" | "cognito";

export const config = {
  apiBase: (env.VITE_API_BASE_URL as string | undefined) || "/api",
  authMode: ((env.VITE_AUTH_MODE as string | undefined) || (env.DEV ? "dev" : "cognito")) as AuthMode,
  cognitoDomain: (env.VITE_COGNITO_DOMAIN as string | undefined) || "",
  cognitoClientId: (env.VITE_COGNITO_CLIENT_ID as string | undefined) || "",
  cognitoRedirectUri: (env.VITE_COGNITO_REDIRECT_URI as string | undefined) || "",
  cognitoLogoutUri: (env.VITE_COGNITO_LOGOUT_URI as string | undefined) || "",
  cognitoIdp: (env.VITE_COGNITO_IDENTITY_PROVIDER as string | undefined) || "",
  rumAppMonitorId: (env.VITE_RUM_APP_MONITOR_ID as string | undefined) || "",
  rumIdentityPoolId: (env.VITE_RUM_IDENTITY_POOL_ID as string | undefined) || "",
  rumRegion: (env.VITE_RUM_REGION as string | undefined) || "",
  /** Share of sessions that send data. Set at build time; the stack's rumSampleRate is the same number. */
  rumSampleRate: Number(env.VITE_RUM_SAMPLE_RATE ?? 1),
  mock: env.VITE_MOCK === "true",
};

export const redirectUri = () => config.cognitoRedirectUri || `${window.location.origin}/auth/callback`;
export const logoutUri = () => config.cognitoLogoutUri || window.location.origin;
