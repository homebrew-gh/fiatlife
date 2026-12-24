/** NoMoXcel wallets that no wallet here counts yet, on Accounts. Nothing when there are none. */
import { useCallback, useEffect, useState } from "react";
import { formatBtc, type BitcoinWallet } from "../../lib/bitcoin";
import type { PeerStatus } from "../../lib/cypherlog";
import { addFollowing, follow, listNomoxcel, uncounted, type NomoxcelWallet } from "../../lib/nomoxcel";

const NEW = "new";

export function NomoxcelWallets({ wallets, onChanged }: { wallets: BitcoinWallet[]; onChanged: () => Promise<unknown> }) {
  const [state, setState] = useState<{ status: PeerStatus; wallets: NomoxcelWallet[] } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  // Read again when a wallet here starts or stops following one.
  const followed = wallets.map((w) => w.nomoxcelRef ?? "").join();
  const load = useCallback(() => listNomoxcel().then(setState, () => setState(null)), []);
  useEffect(() => {
    void load();
  }, [load, followed]);

  if (!state) return null;
  const list = uncounted(state.wallets);
  const follows = wallets.some((w) => w.nomoxcelRef);
  if (state.status !== "ok") {
    const says = state.status === "unavailable" ? "NoMoXcel isn't answering, so its wallets show their last known amounts." : "NoMoXcel no longer accepts your key, so its wallets show their last known amounts. Paste a new key under Settings, Connected apps.";
    return follows ? <p className="text-sm text-muted">{says}</p> : null;
  }
  if (!list.length) return null;

  const count = async (w: NomoxcelWallet, as: string) => {
    setBusy(true);
    setError(null);
    try {
      await (as === NEW ? addFollowing(w) : follow(as, w.ref));
      await onChanged();
      await load();
    } catch (e) {
      setError((e as Error).message);
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="card-quiet p-3 space-y-2 text-sm">
      <p>In NoMoXcel, but not counted here:</p>
      <ul className="space-y-2">
        {list.map((w) => (
          <li key={w.ref} className="flex flex-wrap items-center justify-between gap-2">
            <span>
              {w.name} <span className="text-muted">{formatBtc(w.sats)} BTC</span>
            </span>
            <select className="input w-auto text-sm py-1" aria-label={`Count ${w.name}`} value="" disabled={busy} onChange={(e) => void count(w, e.target.value)}>
              <option value="" disabled>Count it…</option>
              <option value={NEW}>As a new wallet</option>
              {wallets.filter((x) => !x.nomoxcelRef).map((x) => (
                <option key={x.id} value={x.id}>In place of the amount typed for {x.name}</option>
              ))}
            </select>
          </li>
        ))}
      </ul>
      {error ? <p className="text-error" role="alert">{error}</p> : null}
    </div>
  );
}
