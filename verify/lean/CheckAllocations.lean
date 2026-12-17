import Bookspec.Reimbursement

/- An earlier payment may have reversed. A later payment is already
   partly assigned to another purchase. Ask the pinned law whether its
   next link fits, and if so what remains on each side. All units cents. -/
open Bookspec.Reimbursement

def main : IO Unit := do
  for i in [1:65] do
    let prior := Int.ofNat (37 * i)
    let used := Int.ofNat (11 * i)
    let debit := Int.ofNat (3000 + (1237 * i) % 9000)
    let links : List Link := [⟨1, 1, 1, prior⟩, ⟨2, 2, 1, used⟩]
    for reversed in [false, true] do
      let stands := fun (payment : Nat) => !(reversed && payment == 1)
      let boundary := min (remaining 10000 1 1 stands links) (debit - assigned 1 2 links)
      for next in [-1, 0, 1, boundary - 1, boundary, boundary + 1, 10000] do
        let (owed, free) := (add? 10000 debit stands ⟨2,1,1,next⟩ links).getD (-1,-1)
        IO.println (String.intercalate " " ([prior, used, debit, if reversed then 1 else 0,
          next, owed, free].map toString))
