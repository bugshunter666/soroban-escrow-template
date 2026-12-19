#![cfg(test)]

use super::*;
use soroban_sdk::{
    testutils::{Address as _, Ledger, MockAuth, MockAuthInvoke},
    token::{Client as TokenClient, StellarAssetClient},
    Address, Env, IntoVal,
};

struct Setup<'a> {
    env: Env,
    client: EscrowContractClient<'a>,
    payer: Address,
    payee: Address,
    token: Address,
    token_client: TokenClient<'a>,
}

fn setup() -> Setup<'static> {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(1_000);

    let admin = Address::generate(&env);
    let sac = env.register_stellar_asset_contract_v2(admin);
    let token = sac.address();
    let token_client = TokenClient::new(&env, &token);

    let contract_id = env.register(EscrowContract, ());
    let client = EscrowContractClient::new(&env, &contract_id);

    let payer = Address::generate(&env);
    let payee = Address::generate(&env);
    StellarAssetClient::new(&env, &token).mint(&payer, &1_000);

    Setup { env, client, payer, payee, token, token_client }
}

#[test]
fn open_moves_the_money_into_the_contract() {
    let s = setup();
    let id = s.client.open(&s.payer, &s.payee, &s.token, &500, &2_000);
    assert_eq!(id, 0);
    assert_eq!(s.token_client.balance(&s.payer), 500);
    assert_eq!(s.token_client.balance(&s.client.address), 500);

    let escrow = s.client.get(&id);
    assert_eq!(escrow.remaining, 500);
    assert_eq!(escrow.released, 0);
    assert!(!escrow.closed);
}

#[test]
fn open_requires_the_payers_authorisation() {
    let s = setup();
    let id = s.client.open(&s.payer, &s.payee, &s.token, &100, &2_000);
    // mock_all_auths records what the call asked for.
    let auths = s.env.auths();
    assert_eq!(auths.len(), 1);
    assert_eq!(auths[0].0, s.payer);
    assert_eq!(id, 0);
}

#[test]
fn release_pays_the_payee_and_decrements_only_that_escrow() {
    let s = setup();
    let id = s.client.open(&s.payer, &s.payee, &s.token, &500, &2_000);
    s.client.release(&id, &200);

    assert_eq!(s.token_client.balance(&s.payee), 200);
    let escrow = s.client.get(&id);
    assert_eq!(escrow.remaining, 300);
    assert_eq!(escrow.released, 200);
    assert_eq!(s.token_client.balance(&s.client.address), 300);
}

#[test]
fn release_cannot_exceed_the_escrow() {
    let s = setup();
    let id = s.client.open(&s.payer, &s.payee, &s.token, &100, &2_000);
    let result = s.client.try_release(&id, &101);
    assert_eq!(result, Err(Ok(Error::AmountExceedsRemaining)));
    assert_eq!(s.client.get(&id).remaining, 100);
}

#[test]
fn two_escrows_do_not_share_money() {
    let s = setup();
    let other_payer = Address::generate(&s.env);
    StellarAssetClient::new(&s.env, &s.token).mint(&other_payer, &1_000);

    let first = s.client.open(&s.payer, &s.payee, &s.token, &100, &2_000);
    let second = s.client.open(&other_payer, &s.payee, &s.token, &900, &2_000);

    // Drain the first escrow to zero.
    s.client.release(&first, &100);
    assert_eq!(s.client.get(&first).remaining, 0);

    // The second is untouched, and an attempt to release from it is bounded by
    // its own remaining, not by the contract's balance.
    assert_eq!(s.client.get(&second).remaining, 900);
    let over = s.client.try_release(&second, &901);
    assert_eq!(over, Err(Ok(Error::AmountExceedsRemaining)));
}

#[test]
fn refund_returns_the_remainder_and_closes() {
    let s = setup();
    let id = s.client.open(&s.payer, &s.payee, &s.token, &500, &2_000);
    s.client.release(&id, &100);
    s.client.refund(&id);

    assert_eq!(s.token_client.balance(&s.payer), 900);
    let escrow = s.client.get(&id);
    assert!(escrow.closed);
    assert_eq!(escrow.remaining, 0);
    assert_eq!(s.token_client.balance(&s.client.address), 0);
}

#[test]
fn refund_is_refused_after_the_deadline() {
    let s = setup();
    let id = s.client.open(&s.payer, &s.payee, &s.token, &500, &2_000);
    s.env.ledger().set_timestamp(2_000);
    let result = s.client.try_refund(&id);
    assert_eq!(result, Err(Ok(Error::DeadlineReached)));
}

#[test]
fn payee_can_claim_only_after_the_deadline() {
    let s = setup();
    let id = s.client.open(&s.payer, &s.payee, &s.token, &500, &2_000);

    let early = s.client.try_claim(&id);
    assert_eq!(early, Err(Ok(Error::DeadlineNotReached)));

    s.env.ledger().set_timestamp(2_000);
    s.client.claim(&id);

    assert_eq!(s.token_client.balance(&s.payee), 500);
    assert!(s.client.get(&id).closed);
    assert_eq!(s.token_client.balance(&s.client.address), 0);
}

#[test]
fn closed_escrows_take_no_further_actions() {
    let s = setup();
    let id = s.client.open(&s.payer, &s.payee, &s.token, &500, &2_000);
    s.client.refund(&id);

    assert_eq!(s.client.try_release(&id, &1), Err(Ok(Error::EscrowClosed)));
    assert_eq!(s.client.try_refund(&id), Err(Ok(Error::EscrowClosed)));
    assert_eq!(s.client.try_claim(&id), Err(Ok(Error::EscrowClosed)));
}

#[test]
fn open_rejects_a_deadline_in_the_past_and_a_zero_amount() {
    let s = setup();
    assert_eq!(
        s.client.try_open(&s.payer, &s.payee, &s.token, &0, &2_000),
        Err(Ok(Error::AmountNotPositive))
    );
    assert_eq!(
        s.client.try_open(&s.payer, &s.payee, &s.token, &100, &1_000),
        Err(Ok(Error::DeadlineNotFuture))
    );
}

#[test]
fn release_requires_the_payers_auth_not_the_callers() {
    let s = setup();
    let id = s.client.open(&s.payer, &s.payee, &s.token, &500, &2_000);

    // Drop the blanket mock and authorise only the payee. The payer's
    // require_auth must still fail, which is what makes "only the payer can
    // release" true on chain.
    s.env.set_auths(&[]);
    s.env.mock_auths(&[MockAuth {
        address: &s.payee,
        invoke: &MockAuthInvoke {
            contract: &s.client.address,
            fn_name: "release",
            args: (id, 100_i128).into_val(&s.env),
            sub_invokes: &[],
        },
    }]);

    let result = s.client.try_release(&id, &100);
    assert!(result.is_err());
    assert_eq!(s.client.get(&id).remaining, 500);
}
