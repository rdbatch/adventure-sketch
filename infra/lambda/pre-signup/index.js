// Cognito pre-sign-up trigger: link a federated identity to an existing user with the same VERIFIED email.
// Unverified emails are never linked (DESIGN section 5).
const {
  CognitoIdentityProviderClient,
  ListUsersCommand,
  AdminLinkProviderForUserCommand,
} = require("@aws-sdk/client-cognito-identity-provider");

const client = new CognitoIdentityProviderClient({});

exports.client = client;

exports.handler = async (event) => {
  if (event.triggerSource !== "PreSignUp_ExternalProvider") return event;
  const attrs = event.request.userAttributes || {};
  const email = (attrs.email || "").toLowerCase();
  if (!email || String(attrs.email_verified).toLowerCase() !== "true") return event;

  // userName is "<Provider>_<subject>", for example "Google_1234".
  const idx = event.userName.indexOf("_");
  if (idx < 1) return event;
  const providerName = event.userName.slice(0, idx);
  const providerSubject = event.userName.slice(idx + 1);

  const found = await client.send(
    new ListUsersCommand({
      UserPoolId: event.userPoolId,
      Filter: `email = "${email.replace(/["\\]/g, "")}"`,
      Limit: 10,
    }),
  );
  // Link to a user that is itself verified. Prefer a native/primary user over another federated shell.
  const target = (found.Users || []).find(
    (u) =>
      u.Username !== event.userName &&
      (u.Attributes || []).some((a) => a.Name === "email_verified" && a.Value === "true"),
  );
  if (!target) return event;

  await client.send(
    new AdminLinkProviderForUserCommand({
      UserPoolId: event.userPoolId,
      DestinationUser: { ProviderName: "Cognito", ProviderAttributeValue: target.Username },
      SourceUser: {
        ProviderName: providerName,
        ProviderAttributeName: "Cognito_Subject",
        ProviderAttributeValue: providerSubject,
      },
    }),
  );
  return event;
};
