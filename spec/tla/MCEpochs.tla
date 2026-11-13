------------------------------ MODULE MCEpochs ------------------------------
(* Concrete configurations for Epochs.tla. Epoch 1's set is new validators *)
(* (g1..g3, y1): an honest validator's safety state is per epoch (B3), so *)
(* a validator in both sets behaves as two independent ones here.         *)
EXTENDS Epochs, TLC

CONSTANTS h1, h2, h3, z1, g1, g2, g3, y1

Symmetry == Permutations(Honest0) \cup Permutations(Honest1)
FaultAssumptionHolds == FaultAssumption
EqualPower == [v \in SetOf(0) \cup SetOf(1) |-> 1]
=============================================================================
