--------------------------------- MODULE MC ---------------------------------
(* Concrete validator configurations for TLC. Each .cfg file selects one. *)
EXTENDS HotStuff2, TLC

CONSTANTS h1, h2, h3, z1, z2

HonestSymmetry == Permutations(Honest)

(* Only validators of equal power are interchangeable. *)
WeightedSymmetry == Permutations({h2, h3})

FaultAssumptionHolds == FaultAssumption

(* 4 validators, power 1 each, 1 Byzantine: W = 4, quorum 3. *)
EqualPower == [v \in Validators |-> 1]

(* Unequal weights at the fault bound: W = 7, Byzantine power 2 = (W-1)/3, *)
(* quorum 5.                                                               *)
WeightedPower == (h1 :> 1) @@ (h2 :> 2) @@ (h3 :> 2) @@ (z1 :> 2)

(* 3 validators at the fault bound: W = 4, Byzantine power 1, quorum 3.   *)
(* The heavy honest validator h2 is in every certificate; h1 is in none   *)
(* without it.                                                             *)
HeavyPower == (h1 :> 1) @@ (h2 :> 2) @@ (z1 :> 1)

(* Fault bound broken: 2 honest and 2 Byzantine of power 1, so W = 4 and  *)
(* 3B >= W. Expected to violate Safety.                                    *)
BrokenPower == [v \in Validators |-> 1]

=============================================================================
