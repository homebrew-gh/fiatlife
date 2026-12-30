import { Link } from "react-router-dom";

/** Opens Bills with its form already up. */
export const ADD_BILL = { add: true };

export function AddFirstBill() {
  return <Link to="/app/bills" state={ADD_BILL} className="btn-primary text-sm">Add your first bill</Link>;
}
