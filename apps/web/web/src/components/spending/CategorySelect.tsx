import { categoryGroups } from "../../lib/transactions";
import { usePeople } from "../../lib/view";

/** Every category, grouped. `none` is the first choice's words when there is no category. */
export function CategorySelect({ id, value, onChange, none = "Pick a category", label, className = "input" }: { id?: string; value: string; onChange: (key: string) => void; none?: string; label?: string; className?: string }) {
  const people = usePeople();
  return (
    <select id={id} aria-label={label} className={className} value={value} onChange={(e) => onChange(e.target.value)}>
      <option value="">{none}</option>
      {categoryGroups(people).map((g) => (
        <optgroup key={g.label} label={g.label}>
          {g.items.map((i) => <option key={i.key} value={i.key}>{i.label}</option>)}
        </optgroup>
      ))}
    </select>
  );
}
