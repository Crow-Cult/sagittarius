# Architecture decision records

Every decision of the project is a record here, `D-xx-<slug>.md`, keeping the
number it had in the [decision log](../decisions.md). The format, the status
lifecycle, the areas and when a record is required are decided in
[D-179](D-179-adr-format-and-process.md).

To record a decision: copy [template.md](template.md) to the next free number,
fill in every section, and open a pull request with the change it decides,
as [CONTRIBUTING](../../CONTRIBUTING.md#decision-records) describes. The
status in `main` is always true ([D-187](D-187-team-workflow.md)): a pull
request that implements its decision writes `accepted` and is accepted by
the approvals that merge it; a decision left open on purpose merges as
`proposed`; a closed pull request never reaches `main`, and a rejection worth
remembering merges as `rejected`.
