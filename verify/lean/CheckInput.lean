import Bookspec.Input

/- Exercise the pinned unbounded reader. The Rust test consumes each line
   through the production input paths. No local copy of the laws. -/
open Bookspec.Input

private def emit (s : String) : IO Unit := do
  let cents := readAt? s 2
  let fmt (n : Option Int) := n.map toString |>.getD "refuse"
  -- A split CSV column forbids a written minus even on zero. The
  -- unbounded integer alone cannot distinguish negative and positive zero.
  let magnitude := if s.startsWith "-" && cents == some 0 then none else cents
  IO.println (String.intercalate "\t" [s, fmt cents, fmt (magnitude.bind (splitAmount? true)),
    fmt (magnitude.bind (splitAmount? false))])

def main : IO Unit := do
  for s in ["-12.50", "-12,50", "12.49999999999999999999999999999",
            "-0.00000000000000000000000000001", "0", "0.00", "-0", "-0.00", "1_000",
            "0.1_0", "1._5", "--5", "1e-7", "1$2", "1,23,456.00"] do
    emit s
  for n in [1:129] do
    let signText := if n % 2 == 0 then "" else "-"
    let base := signText ++ toString (n * n) ++ "." ++ toString (10 + n % 90)
    for k in [0, 1, 25, 26, 27, 28, 54, 128] do
      let exact := base ++ String.ofList (List.replicate k '0')
      emit exact
      emit (exact ++ "1")
