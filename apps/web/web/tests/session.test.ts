/** Signing in, joining and leaving, against a real server. */
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { finalizeEvent, generateSecretKey, getPublicKey, nip19, nip44, SimplePool } from "nostr-tools";
import { useWebSocketImplementation } from "nostr-tools/pool";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import WebSocket from "ws";
import { send } from "../src/lib/server/http";
import * as session from "../src/lib/server/session";
import { withBunker, type Signer } from "../src/lib/server/signers";
import { startRelay } from "./relay";
import { GOLDEN, PASSWORD, startServer, type TestServer } from "./server";

useWebSocketImplementation(WebSocket);

// The made-up key the golden export was signed with (server/tests/import.rs).
const SAM = new Uint8Array(createHash("sha256").update("fiatlife golden export: a synthetic key").digest());
const signer = (key: Uint8Array): Signer => ({ signEvent: async (e) => finalizeEvent(e, key) });

let server: TestServer;
beforeEach(async () => {
  server = await startServer({ golden: false });
  vi.stubGlobal("fetch", server.browser());
  vi.stubGlobal("location", { origin: server.url });
});
afterEach(() => {
  vi.unstubAllGlobals();
  server.stop();
});

describe("signing in", () => {
  it("nobody is signed in at first", async () => {
    await expect(session.profile()).rejects.toMatchObject({ status: 401 });
  });

  it("a new password signs out everything else, agent keys too, and leaves this browser in", async () => {
    await session.signInWithPassword("sam", PASSWORD);
    await send("/auth/tokens", { json: { kind: "mcp", label: "Budget agent", scopes: ["read"], households: ["home"], allowed_visibilities: ["household"] } });
    const phone = server.browser();
    const json = { "Content-Type": "application/json" };
    await phone("/api/v1/auth/login", { method: "POST", headers: json, body: JSON.stringify({ username: "sam", password: PASSWORD, remember_device: true }) });
    await expect(session.changePassword("not the password", "a new made-up one")).rejects.toThrow("That password is not right.");
    expect((await phone("/api/v1/me/profile")).status).toBe(200);

    await session.changePassword(PASSWORD, "a new made-up one");
    expect(await session.profile()).toMatchObject({ username: "sam" });
    expect((await phone("/api/v1/me/profile")).status).toBe(401);
    const { tokens } = await send<{ tokens: { kind: string }[] }>("/auth/tokens");
    expect(tokens.filter((t) => t.kind === "mcp")).toEqual([]);

    await session.signOut();
    await expect(session.signInWithPassword("sam", PASSWORD)).rejects.toThrow("not right");
    await session.signInWithPassword("sam", "a new made-up one");
  });

  it("with a Nostr key the account has", async () => {
    expect(await session.signInWithNostr(signer(SAM))).toEqual({ ticket: null });
    expect(await session.profile()).toMatchObject({ username: "sam" });
    expect(await session.households()).toEqual([expect.objectContaining({ slug: "home", role: "owner" })]);
  });

  it("not with someone else's", async () => {
    await expect(session.signInWithNostr(signer(generateSecretKey()))).rejects.toThrow(/no account/i);
    await expect(session.profile()).rejects.toMatchObject({ status: 401 });
  });

  it("with a password, and not with a wrong one", async () => {
    await expect(session.signInWithPassword("sam", "wrong wrong wrong")).rejects.toThrow(/not right/i);
    await session.signInWithPassword(" Sam ", PASSWORD);
    expect(await session.profile()).toMatchObject({ username: "sam" });
  });

  it("and out", async () => {
    await session.signInWithPassword("sam", PASSWORD);
    await session.signOut();
    await expect(session.profile()).rejects.toMatchObject({ status: 401 });
  });
});

describe("a remote signer", () => {
  let relay: Awaited<ReturnType<typeof startRelay>>;
  beforeEach(async () => void (relay = await startRelay()));
  afterEach(() => relay.stop());

  /** Answers as a bunker does. `secret` is what its link carries. */
  function bunker(key: Uint8Array, secret: string) {
    const pool = new SimplePool();
    const me = getPublicKey(key);
    const asked: string[] = [];
    pool.subscribe([relay.url], { kinds: [24133], "#p": [me] }, {
      onevent: (e) => {
        const ck = nip44.getConversationKey(key, e.pubkey);
        const { id, method, params } = JSON.parse(nip44.decrypt(e.content, ck)) as { id: string; method: string; params: string[] };
        asked.push(method);
        const answer =
          method === "connect" ? (params[1] === secret ? { result: "ack" } : { error: "bad secret" })
          : method === "get_public_key" ? { result: me }
          : method === "sign_event" ? { result: JSON.stringify(finalizeEvent(JSON.parse(params[0]!), key)) }
          : { error: "not supported" };
        const content = nip44.encrypt(JSON.stringify({ id, ...answer }), ck);
        void Promise.all(pool.publish([relay.url], finalizeEvent({ kind: 24133, created_at: Math.floor(Date.now() / 1000), tags: [["p", e.pubkey]], content }, key)));
      },
    });
    return { link: `bunker://${me}?relay=${encodeURIComponent(relay.url)}&secret=${secret}`, asked, close: () => pool.destroy() };
  }

  it("signs in through its bunker link", async () => {
    const b = bunker(SAM, "s3cret");
    await withBunker(b.link, () => {}, (s) => session.signInWithNostr(s));
    expect(await session.profile()).toMatchObject({ username: "sam" });
    expect(b.asked).toContain("sign_event");
    b.close();
  });

  it("a refused or unreadable link says so", async () => {
    const b = bunker(SAM, "s3cret");
    await expect(withBunker(b.link.replace("s3cret", "other"), () => {}, (s) => session.signInWithNostr(s))).rejects.toThrow(/bad secret/);
    await expect(withBunker("https://example.com", () => {}, (s) => session.signInWithNostr(s))).rejects.toThrow(/bunker:\/\//);
    b.close();
  });
});

describe("a second person", () => {
  const asSam = () => session.signInWithPassword("sam", PASSWORD);

  it("joins by link with a password, no Nostr needed", async () => {
    await asSam();
    session.openHousehold("home");
    const { link } = await session.invite({ email: "pat@example.com" });
    const token = new URL(link!).hash.replace("#token=", "");
    vi.stubGlobal("fetch", server.browser());
    await session.acceptInvitation({ token, username: "Pat", displayName: "Pat", password: "another made-up one" });
    expect(await session.profile()).toMatchObject({ username: "pat", display_name: "Pat" });
    expect(await session.households()).toEqual([expect.objectContaining({ slug: "home", role: "contributor" })]);
    expect((await session.members()).map((m) => m.username)).toEqual(["pat", "sam"]);
  });

  it("joins with their own Nostr key", async () => {
    await asSam();
    session.openHousehold("home");
    const key = generateSecretKey();
    expect((await session.invite({ npub: nip19.npubEncode(getPublicKey(key)) })).link).toBeNull();
    expect(await session.invitations()).toHaveLength(1);
    vi.stubGlobal("fetch", server.browser());
    const { ticket } = await session.signInWithNostr(signer(key));
    expect(ticket).toBeTruthy();
    await session.acceptInvitation({ ticket: ticket!, username: "pat", displayName: "" });
    expect(await session.profile()).toMatchObject({ username: "pat", display_name: "pat" });
  });

  it("an invitation can be taken back", async () => {
    await asSam();
    session.openHousehold("home");
    const { id, link } = await session.invite({ email: "pat@example.com" });
    await session.revokeInvitation(id);
    expect(await session.invitations()).toEqual([]);
    vi.stubGlobal("fetch", server.browser());
    await expect(session.acceptInvitation({ token: link!.split("=")[1]!, username: "pat", displayName: "", password: "another made-up one" })).rejects.toThrow(/invitation/i);
  });
});

describe("importing an export", () => {
  const zip = (bytes: Uint8Array) => new Blob([new Uint8Array(bytes)]);

  it("says when it was made with another key, and when it isn't an export", async () => {
    server.stop();
    server = await startServer({ golden: false, key: false });
    vi.stubGlobal("fetch", server.browser());
    await session.signInWithPassword("sam", PASSWORD);
    session.openHousehold("home");
    await expect(session.importZip(zip(readFileSync(GOLDEN)), true)).rejects.toThrow(/different Nostr key/);
    await expect(session.importZip(zip(new Uint8Array([1, 2, 3])), true)).rejects.toThrow(/isn't a complete/);
  });

  it("takes one made with the account's key", async () => {
    await session.signInWithPassword("sam", PASSWORD);
    session.openHousehold("home");
    expect(await session.importZip(zip(readFileSync(GOLDEN)), true)).toMatchObject({ status: "ok", dry_run: true });
  });
});

describe("the Nostr keys on an account", () => {
  const EVERYDAY = generateSecretKey();
  const keys = async () => (await session.nostrKeys()).map((k) => k.pubkey);

  it("a second key is added by signing with it, and then signs in", async () => {
    await session.signInWithPassword("sam", PASSWORD);
    await session.addNostrKey(signer(EVERYDAY), "Browser", PASSWORD);
    expect(await session.nostrKeys()).toEqual([expect.anything(), expect.objectContaining({ pubkey: getPublicKey(EVERYDAY), label: "Browser" })]);
    await session.signOut();
    await session.signInWithNostr(signer(EVERYDAY));
    expect(await session.profile()).toMatchObject({ username: "sam" });
  });

  it("not without the password, and not twice", async () => {
    await session.signInWithPassword("sam", PASSWORD);
    await expect(session.addNostrKey(signer(EVERYDAY), "Browser", "wrong wrong wrong")).rejects.toThrow(/password is not right/i);
    expect(await keys()).toEqual([getPublicKey(SAM)]);
    await expect(session.addNostrKey(signer(SAM), "Again", PASSWORD)).rejects.toThrow(/already/i);
  });

  it("a removed key no longer signs in", async () => {
    await session.signInWithPassword("sam", PASSWORD);
    await session.addNostrKey(signer(EVERYDAY), "Browser", PASSWORD);
    await expect(session.removeNostrKey(getPublicKey(EVERYDAY), "wrong wrong wrong")).rejects.toThrow(/password is not right/i);
    await session.removeNostrKey(getPublicKey(EVERYDAY), PASSWORD);
    expect(await keys()).toEqual([getPublicKey(SAM)]);
    await expect(session.signInWithNostr(signer(EVERYDAY))).rejects.toThrow(/no account/i);
  });
});
