import type { BankAccount } from "../../lib/bankAccount";
import { useBankAccountsData } from "../../lib/bankAccountsData";
import { BankAccountSheet } from "./BankAccountSheet";

/** Adds or edits a bank account: open while `account` is set, and new when it has no id. */
export function BankAccountEditor({ account, onClose }: { account: BankAccount | null; onClose: () => void }) {
  const { accounts, saving, saveAccount, deleteAccount } = useBankAccountsData();
  return (
    <BankAccountSheet
      open={account != null}
      account={account}
      onClose={onClose}
      onSave={async ({ name, type, balance }) => {
        const base = accounts.find((a) => a.id && a.id === account?.id) ?? account ?? { id: "", name: "" };
        const manualBalance =
          !base.simplefinAccountKey && balance !== (base.balance ?? null)
            ? { balance, availableBalance: null, balanceAsOf: balance == null ? null : Date.now() }
            : {};
        await saveAccount({ ...base, name, type, ...manualBalance, updatedAt: Date.now() });
      }}
      onDelete={account?.id ? () => deleteAccount(account) : undefined}
      saving={saving}
    />
  );
}
