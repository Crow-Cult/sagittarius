------------------------------ MODULE Epochs ------------------------------
(***************************************************************************)
(* Safety model of the epoch handoff (D-135, E6.1) on top of the rules of *)
(* HotStuff2.tla: two epochs, each with its own validator set, and the    *)
(* boundary rules of docs/protocol.md:                                    *)
(*                                                                         *)
(*   B1 Epoch e may certify blocks above its boundary height (the suffix:  *)
(*      empty blocks that let the boundary block commit), but its commit  *)
(*      rule finalizes only blocks at or below the boundary height.       *)
(*   B2 The closing block of epoch e is its finalized block at the        *)
(*      boundary height. The first block of epoch e + 1 has the closing    *)
(*      block as parent, justified by the closing proof, which ranks as   *)
(*      view 0 for locks (like genesis).                                  *)
(*   B3 Each epoch runs the vote rule, the lock and C1 among its own       *)
(*      certificates; a certificate of one epoch never justifies or       *)
(*      commits a block of another (its signatures name the epoch).       *)
(*                                                                         *)
(* Over-approximations, as in HotStuff2.tla: Byzantine validators sign   *)
(* everything; any validator of an epoch proposes any number of blocks    *)
(* per view up to BlocksPerView; honest validators vote in any view above *)
(* their last vote of that epoch, in either epoch at any time (an honest  *)
(* validator of epoch e may keep voting after epoch e + 1 started); every *)
(* certificate is visible to every node. Reductions R1 to R3 of           *)
(* HotStuff2.tla apply per epoch. Heights order the chain across epochs,  *)
(* since views restart at each epoch.                                     *)
(*                                                                         *)
(* StartFromCommit and Truncate are TRUE for the protocol; each is FALSE  *)
(* only in a negative control.                                            *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets

CONSTANTS
    Honest0, Byzantine0,    \* epoch 0's validator set
    Honest1, Byzantine1,    \* epoch 1's validator set
    Power,                  \* voting power of every validator of both sets
    MaxView0, MaxView1,     \* views per epoch; each epoch starts at view 0
    BlocksPerView,
    Boundary,               \* epoch 0's boundary height
    StartFromCommit,        \* B2: epoch 1 starts only from the closing block
    Truncate                \* B1: epoch 0 finalizes nothing above the boundary

Epochs == {0, 1}
HonestOf(e) == IF e = 0 THEN Honest0 ELSE Honest1
ByzantineOf(e) == IF e = 0 THEN Byzantine0 ELSE Byzantine1
SetOf(e) == HonestOf(e) \cup ByzantineOf(e)
HonestAll == Honest0 \cup Honest1
MaxView == IF MaxView0 > MaxView1 THEN MaxView0 ELSE MaxView1
MaxHeight == MaxView0 + MaxView1

ASSUME Honest0 \cap Byzantine0 = {} /\ Honest1 \cap Byzantine1 = {}
ASSUME Power \in [SetOf(0) \cup SetOf(1) -> Nat \ {0}]
ASSUME Boundary \in Nat \ {0} /\ Boundary < MaxView0
ASSUME StartFromCommit \in BOOLEAN /\ Truncate \in BOOLEAN

RECURSIVE SumPower(_)
SumPower(S) ==
    IF S = {} THEN 0
    ELSE LET v == CHOOSE x \in S : TRUE IN Power[v] + SumPower(S \ {v})

(* Constant per epoch; zero-arity definitions so TLC evaluates them once. *)
Total0 == SumPower(SetOf(0))
Total1 == SumPower(SetOf(1))
Byz0 == SumPower(Byzantine0)
Byz1 == SumPower(Byzantine1)
TotalPower(e) == IF e = 0 THEN Total0 ELSE Total1
ByzantinePower(e) == IF e = 0 THEN Byz0 ELSE Byz1
Quorum(e) == TotalPower(e) - (TotalPower(e) - 1) \div 3
Needed0 == Quorum(0) - Byz0
Needed1 == Quorum(1) - Byz1
Needed(e) == IF e = 0 THEN Needed0 ELSE Needed1
FaultAssumption == \A e \in Epochs : 3 * ByzantinePower(e) < TotalPower(e)
ASSUME \A e \in Epochs : ByzantinePower(e) < Quorum(e)

(* Block <<e, v, k>> is the k-th proposal of view v in epoch e. *)
Genesis == <<0, 0, 1>>
NoBlock == <<0, 0, 0>>
Ids == {Genesis}
       \cup ({0} \X (1..MaxView0) \X (1..BlocksPerView))
       \cup ({1} \X (1..MaxView1) \X (1..BlocksPerView))
EpochOf(b) == b[1]
ViewOf(b) == b[2]

VARIABLES
    parent,         \* parent[b], or NoBlock if b is not proposed
    height,         \* height[b]: the parent's plus one
    tally,          \* honest power voted for b, capped at Needed (R1, R2)
    lastVoted,      \* lastVoted[e][h]: h's last voted view in epoch e
    lockedView      \* lockedView[e][h]: view of h's lock in epoch e

vars == <<parent, height, tally, lastVoted, lockedView>>

Exists(b) == b = Genesis \/ parent[b] # NoBlock
Blocks == {b \in Ids : Exists(b)}
Certified(b) == b = Genesis \/ (Exists(b) /\ tally[b] = Needed(EpochOf(b)))
CertifiedBlocks == {b \in Blocks : Certified(b)}

TypeOK ==
    /\ parent \in [Ids -> Ids \cup {NoBlock}]
    /\ height \in [Ids -> 0..MaxHeight]
    /\ tally \in [Ids -> 0..Needed(0) \cup 0..Needed(1)]
    /\ lastVoted \in [Epochs -> [HonestAll -> 0..MaxView]]
    /\ lockedView \in [Epochs -> [HonestAll -> 0..MaxView]]

Init ==
    /\ parent = [b \in Ids |-> NoBlock]
    /\ height = [b \in Ids |-> 0]
    /\ tally = [b \in Ids |-> 0]
    /\ lastVoted = [e \in Epochs |-> [h \in HonestAll |-> 0]]
    /\ lockedView = [e \in Epochs |-> [h \in HonestAll |-> 0]]

-----------------------------------------------------------------------------
(* Chain relations, by height: views restart at each epoch, heights do    *)
(* not, and a child is always one above its parent.                       *)

RECURSIVE AncestorOrSelf(_, _)
AncestorOrSelf(a, d) ==
    IF a = d THEN TRUE
    ELSE IF height[d] <= height[a] THEN FALSE
    ELSE AncestorOrSelf(a, parent[d])

Conflicting(a, b) == ~AncestorOrSelf(a, b) /\ ~AncestorOrSelf(b, a)

(* C1 within epoch e (B3): b is directly committed when its certified    *)
(* child of the same epoch is from the next view.                         *)
DirectlyCommitted(e, cert) ==
    {parent[c] : c \in {x \in cert \ {Genesis} :
                            /\ EpochOf(x) = e
                            /\ EpochOf(parent[x]) = e
                            /\ ViewOf(x) = ViewOf(parent[x]) + 1}}

(* B1: epoch 0 finalizes the ancestors of its commits up to the boundary. *)
Final(e, cert) ==
    {b \in Blocks :
        /\ EpochOf(b) = e
        /\ (e = 0 /\ Truncate) => height[b] <= Boundary
        /\ \E d \in DirectlyCommitted(e, cert) : AncestorOrSelf(b, d)}

(* B2: the blocks epoch 1 may start from. *)
Closing(cert) ==
    IF StartFromCommit
    THEN {b \in Final(0, cert) : height[b] = Boundary}
    ELSE {b \in cert : EpochOf(b) = 0 /\ height[b] = Boundary}

-----------------------------------------------------------------------------
CanVote(h, e, v, jv) ==
    /\ h \in HonestOf(e)
    /\ v > lastVoted[e][h]
    /\ jv >= lockedView[e][h]

CastVote(h, e, b, v, jv) ==
    /\ tally' = [tally EXCEPT ![b] =
                    IF @ + Power[h] >= Needed(e) THEN Needed(e) ELSE @ + Power[h]]
    /\ lastVoted' = [lastVoted EXCEPT ![e][h] = v]
    /\ lockedView' = [lockedView EXCEPT ![e][h] = jv]

(* The view the justify of a block with parent p ranks as in epoch e:    *)
(* the parent's view within the epoch, 0 for the closing proof (B2).     *)
JustifyView(e, p) == IF EpochOf(p) = e THEN ViewOf(p) ELSE 0

ProposeAndVote(h, e, v, k, p) ==
    LET b == <<e, v, k>> IN
    /\ ~Exists(b)
    /\ \A j \in 1..(k - 1) : Exists(<<e, v, j>>)
    /\ CanVote(h, e, v, JustifyView(e, p))
    /\ parent' = [parent EXCEPT ![b] = p]
    /\ height' = [height EXCEPT ![b] = height[p] + 1]
    /\ CastVote(h, e, b, v, JustifyView(e, p))

HonestVote(h, b) ==
    LET e == EpochOf(b) IN
    /\ CanVote(h, e, ViewOf(b), JustifyView(e, parent[b]))
    /\ CastVote(h, e, b, ViewOf(b), JustifyView(e, parent[b]))
    /\ UNCHANGED <<parent, height>>

(* Parents: a certified block of the same epoch from an earlier view, or, *)
(* in epoch 1, a closing block (B2).                                      *)
Next ==
    LET cert == CertifiedBlocks
        closing == Closing(cert)
    IN
    \/ \E v \in 1..MaxView0, k \in 1..BlocksPerView, h \in Honest0 :
          \E p \in {x \in cert : EpochOf(x) = 0 /\ ViewOf(x) < v} :
              ProposeAndVote(h, 0, v, k, p)
    \/ \E v \in 1..MaxView1, k \in 1..BlocksPerView, h \in Honest1 :
          \E p \in {x \in cert : EpochOf(x) = 1 /\ ViewOf(x) < v} \cup closing :
              ProposeAndVote(h, 1, v, k, p)
    \/ \E b \in Blocks \ cert : \E h \in HonestOf(EpochOf(b)) : HonestVote(h, b)

Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
(* Properties expected to hold. *)

Finalized == Final(0, CertifiedBlocks) \cup Final(1, CertifiedBlocks)

(* Safety across the boundary: every finalized block, of either epoch, is *)
(* on one chain.                                                           *)
Safety ==
    LET fin == Finalized IN \A a, b \in fin : ~Conflicting(a, b)

(* B2 is well defined: at most one closing block. *)
OneClosingBlock == Cardinality(Closing(CertifiedBlocks)) <= 1

(* Lemma 1 per epoch: at most one certified block per view. *)
OneCertificatePerView ==
    LET cert == CertifiedBlocks \ {Genesis}
    IN \A a, b \in cert :
           EpochOf(a) = EpochOf(b) /\ ViewOf(a) = ViewOf(b) => a = b

(* Every block of epoch 1 descends from the closing block. *)
EpochOneDescendsFromClosing ==
    LET closing == Closing(CertifiedBlocks)
    IN \A b \in Blocks :
           EpochOf(b) = 1 => \E t \in closing : AncestorOrSelf(t, b)

LockMonotonic ==
    [][\A e \in Epochs, h \in HonestAll :
           lockedView'[e][h] >= lockedView[e][h]]_vars

-----------------------------------------------------------------------------
(* Witnesses, expected to be VIOLATED, so the checks are not vacuous: the *)
(* model reaches epoch 1 commits and certified suffix blocks.             *)

NoEpochOneCommit == Final(1, CertifiedBlocks) = {}

NoCertifiedSuffix ==
    \A b \in CertifiedBlocks : EpochOf(b) = 0 => height[b] <= Boundary

=============================================================================
