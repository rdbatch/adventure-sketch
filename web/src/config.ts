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
  mock: env.VITE_MOCK === "true",
};

export const redirectUri = () => config.cognitoRedirectUri || `${window.location.origin}/auth/callback`;
export const logoutUri = () => config.cognitoLogoutUri || window.location.origin;
