#![no_std]

//! A milestone-free escrow for a single pair of parties, holding one token.
//!
//! A payer opens an escrow naming a payee, a token and an amount, and the money
//! moves into this contract. From there the payer can release parts of it to the
//! payee, or refund the remainder to themselves and close. If the payer goes
//! quiet, the payee can claim the remainder once the deadline has passed.
//!
//! The contract never pays one escrow out of another's money. Its token balance
//! is the sum of every open escrow's budget, so every payout is checked against
//! that escrow's own `remaining` field and decremented in the same call. A
//! contract that trusted its own balance would let the second escrow spend the
//! first one's coins.

use soroban_sdk::{contract, contracterror, contractimpl, contracttype, token, Address, Env};

/// One escrow. `remaining` is what this escrow still holds, not what the
/// contract holds.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Escrow {
    pub id: u64,
    pub payer: Address,
    pub payee: Address,
    pub token: Address,
    /// Still held for this escrow.
    pub remaining: i128,
    /// Already paid out of this escrow.
    pub released: i128,
    /// Unix seconds. After this the payee may claim the remainder.
    pub deadline: u64,
    pub closed: bool,
}

#[contracttype]
pub enum DataKey {
    NextId,
    Escrow(u64),
}

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    AmountNotPositive = 1,
    DeadlineNotFuture = 2,
    EscrowNotFound = 3,
    EscrowClosed = 4,
    NotPayer = 5,
    NotPayee = 6,
    AmountExceedsRemaining = 7,
    DeadlineNotReached = 8,
    DeadlineReached = 9,
}

#[contract]
pub struct EscrowContract;

#[contractimpl]
impl EscrowContract {
    /// Opens an escrow and pulls `amount` of `token` from the payer.
    ///
    /// Returns the new escrow id.
    pub fn open(
        env: Env,
        payer: Address,
        payee: Address,
        token: Address,
        amount: i128,
        deadline: u64,
    ) -> Result<u64, Error> {
        payer.require_auth();
        if amount <= 0 {
            return Err(Error::AmountNotPositive);
        }
        if deadline <= env.ledger().timestamp() {
            return Err(Error::DeadlineNotFuture);
        }

        let id: u64 = env.storage().instance().get(&DataKey::NextId).unwrap_or(0);
        env.storage().instance().set(&DataKey::NextId, &(id + 1));

        let escrow = Escrow {
            id,
            payer: payer.clone(),
            payee,
            token: token.clone(),
            remaining: amount,
            released: 0,
            deadline,
            closed: false,
        };
        env.storage().persistent().set(&DataKey::Escrow(id), &escrow);

        token::Client::new(&env, &token).transfer(&payer, &env.current_contract_address(), &amount);

        Ok(id)
    }

    /// Pays part of an open escrow to the payee. Only the payer can do this.
    pub fn release(env: Env, id: u64, amount: i128) -> Result<(), Error> {
        let mut escrow = Self::load(&env, id)?;
        if escrow.closed {
            return Err(Error::EscrowClosed);
        }
        escrow.payer.require_auth();
        if amount <= 0 || amount > escrow.remaining {
            return Err(Error::AmountExceedsRemaining);
        }

        escrow.remaining -= amount;
        escrow.released += amount;
        env.storage().persistent().set(&DataKey::Escrow(id), &escrow);

        token::Client::new(&env, &escrow.token).transfer(
            &env.current_contract_address(),
            &escrow.payee,
            &amount,
        );
        Ok(())
    }

    /// Returns the remainder to the payer and closes the escrow. Only the payer
    /// can do this, and only before the deadline, so a payer cannot close an
    /// escrow out from under a payee who is waiting for it to expire.
    pub fn refund(env: Env, id: u64) -> Result<(), Error> {
        let mut escrow = Self::load(&env, id)?;
        if escrow.closed {
            return Err(Error::EscrowClosed);
        }
        escrow.payer.require_auth();
        if env.ledger().timestamp() >= escrow.deadline {
            return Err(Error::DeadlineReached);
        }

        let amount = escrow.remaining;
        escrow.remaining = 0;
        escrow.closed = true;
        env.storage().persistent().set(&DataKey::Escrow(id), &escrow);

        if amount > 0 {
            token::Client::new(&env, &escrow.token).transfer(
                &env.current_contract_address(),
                &escrow.payer,
                &amount,
            );
        }
        Ok(())
    }

    /// After the deadline the payee can take the remainder. This is the path
    /// that stops a payer from holding funds indefinitely by never releasing.
    pub fn claim(env: Env, id: u64) -> Result<(), Error> {
        let mut escrow = Self::load(&env, id)?;
        if escrow.closed {
            return Err(Error::EscrowClosed);
        }
        escrow.payee.require_auth();
        if env.ledger().timestamp() < escrow.deadline {
            return Err(Error::DeadlineNotReached);
        }

        let amount = escrow.remaining;
        escrow.remaining = 0;
        escrow.released += amount;
        escrow.closed = true;
        env.storage().persistent().set(&DataKey::Escrow(id), &escrow);

        if amount > 0 {
            token::Client::new(&env, &escrow.token).transfer(
                &env.current_contract_address(),
                &escrow.payee,
                &amount,
            );
        }
        Ok(())
    }

    /// Read one escrow.
    pub fn get(env: Env, id: u64) -> Result<Escrow, Error> {
        Self::load(&env, id)
    }

    fn load(env: &Env, id: u64) -> Result<Escrow, Error> {
        env.storage()
            .persistent()
            .get(&DataKey::Escrow(id))
            .ok_or(Error::EscrowNotFound)
    }
}

#[cfg(test)]
mod test;
