import { useState } from "react";
import { OWN_SERVER } from "../../lib/api";
import {
  BANK_ACCOUNT_TYPE_LABELS,
  bankAccountType,
  type BankAccount,
} from "../../lib/bankAccount";
import { useBankAccountsData } from "../../lib/bankAccountsData";
import { formatUsd } from "../../lib/format";
import { BankAccountEditor } from "./BankAccountEditor";

/** Settings → Accounts: the bank and investment accounts. */
export function AccountsSection() {
  const {
    accounts: bankAccounts,
    loading: bankLoading,
    error: bankError,
    saving: bankSaving,
  } = useBankAccountsData();
  const [editingBank, setEditingBank] = useState<BankAccount | null>(null);

  return (
    <>
      <section className="card p-5 space-y-3">
        <div>
          <h2 className="font-medium text-body">Accounts</h2>
          <p className="text-sm text-muted mt-1">
            Checking, savings, retirement, and investment accounts. Checking
            and savings can be tagged as a bill&apos;s pay-from account. No
            credentials stored{OWN_SERVER ? "" : " — syncs to your relay for Android too"}.
          </p>
        </div>
        {bankLoading ? (
          <p className="text-sm text-muted">Loading accounts…</p>
        ) : null}
        {bankError ? (
          <p className="text-sm text-error" role="alert">
            {bankError}
          </p>
        ) : null}
        {!bankLoading && bankAccounts.length === 0 ? (
          <p className="text-sm text-muted">No accounts yet.</p>
        ) : (
          <ul className="divide-y divide-outline rounded-lg border border-outline">
            {bankAccounts.map((account) => (
              <li key={account.id}>
                <button
                  type="button"
                  className="w-full flex items-center justify-between gap-3 px-4 py-3 text-left hover:bg-surfaceVariant/50 transition-colors"
                  onClick={() => {
                    setEditingBank(account);
                  }}
                >
                  <span className="min-w-0">
                    <span className="block font-medium truncate">
                      {account.name}
                    </span>
                    <span className="block text-xs text-muted">
                      {BANK_ACCOUNT_TYPE_LABELS[bankAccountType(account)]}
                      {account.simplefinAccountKey ? " · Synced" : ""}
                    </span>
                  </span>
                  <span className="money text-sm shrink-0">
                    {account.balance != null ? formatUsd(account.balance) : "Edit"}
                  </span>
                </button>
              </li>
            ))}
          </ul>
        )}
        <button
          type="button"
          className="btn-ghost w-full"
          onClick={() => {
            setEditingBank({ id: "", name: "" });
          }}
          disabled={bankSaving}
        >
          + Add account
        </button>
      </section>

      <BankAccountEditor account={editingBank} onClose={() => setEditingBank(null)} />
    </>
  );
}
