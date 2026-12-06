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
      .mockResolvedValueOnce({ Users: [{ Username: "abc", UserStatus: "CONFIRMED", Attributes: [{ Name: "email_verified", Value: "true" }] }] })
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

  test("ignores a federated-only match (not a valid link destination)", async () => {
    send.mockResolvedValueOnce({
      Users: [{ Username: "Google_999", UserStatus: "EXTERNAL_PROVIDER", Attributes: [{ Name: "email_verified", Value: "true" }] }],
    });
    const ev = base("true");
    expect(await mod.handler(ev)).toBe(ev);
    expect(send).toHaveBeenCalledTimes(1);
  });

  test("returns the event unlinked when linking is rejected", async () => {
    send
      .mockResolvedValueOnce({ Users: [{ Username: "abc", UserStatus: "CONFIRMED", Attributes: [{ Name: "email_verified", Value: "true" }] }] })
      .mockRejectedValueOnce(Object.assign(new Error("bad destination"), { name: "InvalidParameterException" }));
    const ev = base("true");
    expect(await mod.handler(ev)).toBe(ev);
  });

  test("still fails sign-up on other errors", async () => {
    send
      .mockResolvedValueOnce({ Users: [{ Username: "abc", UserStatus: "CONFIRMED", Attributes: [{ Name: "email_verified", Value: "true" }] }] })
      .mockRejectedValueOnce(Object.assign(new Error("slow down"), { name: "TooManyRequestsException" }));
    await expect(mod.handler(base("true"))).rejects.toThrow("slow down");
  });
});
