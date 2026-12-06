// eslint-disable-next-line @typescript-eslint/no-require-imports
const mod = require("../lambda/pre-signup/index.js");

const base = (verified: string) => ({
  triggerSource: "PreSignUp_ExternalProvider",
  userPoolId: "us-east-2_x",
  userName: "Google_123",
  request: { userAttributes: { email: "A@Example.com", email_verified: verified } },
});

describe("pre-sign-up linking", () => {
  const send = jest.spyOn(mod.client, "send");
  beforeEach(() => send.mockReset());

  test("links to an existing verified user with the same email", async () => {
    send
      .mockResolvedValueOnce({ Users: [{ Username: "abc", Attributes: [{ Name: "email_verified", Value: "true" }] }] })
      .mockResolvedValueOnce({});
    await mod.handler(base("true"));
    expect(send).toHaveBeenCalledTimes(2);
    expect((send.mock.calls[1][0] as any).input).toMatchObject({
      DestinationUser: { ProviderName: "Cognito", ProviderAttributeValue: "abc" },
      SourceUser: { ProviderName: "Google", ProviderAttributeValue: "123" },
    });
  });

  test("never links an unverified email", async () => {
    await mod.handler(base("false"));
    expect(send).not.toHaveBeenCalled();
  });

  test("does nothing when no other user exists", async () => {
    send.mockResolvedValueOnce({ Users: [] });
    await mod.handler(base("true"));
    expect(send).toHaveBeenCalledTimes(1);
  });
});
