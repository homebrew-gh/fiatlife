/** Whose records the screens show: everyone's, or one person's (SCHEMA §1.6). */
import { createContext, useContext, useMemo } from "react";
import type { SalaryConfig } from "./salary";

export type View = {
  /** A person's user id, or null for everyone. */
  person: string | null;
  mine: boolean;
  people: { id: string; name: string }[];
  show: (person: string | null) => void;
  /** Undefined for a joint record, which only counts in the combined view. */
  owner: (type: string, id: string) => string | undefined;
  /** What the other people share of their pay, by user id. */
  othersPay: { userId: string; name: string; pay: SalaryConfig | null }[];
};

/** The relay build has one person, so it shows everything. */
export const ViewContext = createContext<View>({ person: null, mine: true, people: [], show: () => {}, owner: () => undefined, othersPay: [] });

export const useView = () => useContext(ViewContext);
export const usePeople = () => useView().people;

/** `list`, less what the chosen view leaves out. */
export function useShown<T>(type: string, list: T[], id: (item: T) => string): T[] {
  const { person, owner } = useView();
  return useMemo(() => (person == null ? list : list.filter((x) => owner(type, id(x)) === person)), [list, person, owner, type, id]);
}

/** Ids for `useShown`, kept outside components so lists aren't filtered anew each render. */
export const recordId = (x: { id: string }) => x.id;
export const billId = (x: { bill: { id: string } }) => x.bill.id;
