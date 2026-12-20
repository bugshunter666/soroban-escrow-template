# soroban escrow template

[![ci](https://github.com/bugshunter666/soroban-escrow-template/actions/workflows/ci.yml/badge.svg)](https://github.com/bugshunter666/soroban-escrow-template/actions/workflows/ci.yml)

A small escrowed payment contract for Stellar's Soroban, written to be read and
copied rather than deployed as is. Two parties, one token, and a deadline: the
payer funds an escrow, releases parts of it to the payee, or takes the remainder
back before the deadline. If the payer goes quiet, the payee can claim what is
left once the deadline has passed.

It is deliberately small. The point is the accounting rule and the authorization
rule, both of which are the parts people get wrong when they write their first
escrow.

## Quick start

```bash
cargo test
```

Eleven tests, no network, no node, no wasm target needed. They run against the
Soroban host in test mode with a real Stellar asset contract.

To build the wasm:

```bash
rustup target add wasm32-unknown-unknown
cargo build --target wasm32-unknown-unknown --release
# or, with the Stellar CLI installed:
stellar contract build
```

## What it enforces

1. **Per escrow accounting.** The contract's token balance is the sum of every
   open escrow's `remaining`. A contract that paid out against its own balance
   would let the second escrow spend the first one's money, so every payout is
   checked against that escrow's own `remaining` and decremented in the same
   call. `test::two_escrows_do_not_share_money` is the test for this.
2. **Who can do what.** Only the payer can `release` or `refund`; only the payee
   can `claim`. The authorization is on the stored address, not on the caller, so
   a stranger calling `release` fails. `test::release_requires_the_payers_auth_not_the_callers`
   checks that the payee's authorization is not enough.
3. **The deadline cuts both ways.** Before the deadline the payer can refund and
   the payee cannot claim. After it, the payer can no longer refund and the payee
   can claim the remainder. Neither party can strand the other's money.

## Layout

```
contracts/escrow/src/lib.rs    the contract
contracts/escrow/src/test.rs   the tests
```

## Storage

One `instance` entry for the next id, one `persistent` entry per escrow. In
production, persistent entries need their TTL extended or they will be archived
and the escrow will look like it never existed. That is not implemented here on
purpose: the right TTL policy depends on how long your deadlines are, and it is
better written next to that decision than hidden in a template.

## What this does not do

- One token per escrow. Multiple tokens would be a second map key, not a
  redesign, but it is not here.
- No arbiter, no dispute path. A real escrow usually wants one.
- No partial refund: `refund` takes everything that is left.
- No fee, no upgrade path, no admin.

## Extending it

- Milestones: replace `remaining` with a vector of `(amount, released)` per
  milestone and check each release against its own entry.
- Arbiter: add a third address that can `refund` after the deadline instead of
  the payee claiming.
- Multiple tokens: key escrows by `(id)` and store the token per escrow, which is
  already what happens; the limitation is in the tests, not the contract.

## License

MIT.
