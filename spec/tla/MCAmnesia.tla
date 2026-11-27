------------------------------ MODULE MCAmnesia -----------------------------
(* Configurations for Amnesia.tla (E9.5, D-223). *)
EXTENDS Amnesia, TLC

CONSTANTS h1, h2, h3, z1, z2

HonestSymmetry == Permutations(Honest)
ByzantineSymmetry == Permutations(Byzantine)
Symmetry == HonestSymmetry \cup ByzantineSymmetry

EqualPower == [v \in Validators |-> 1]
=============================================================================
