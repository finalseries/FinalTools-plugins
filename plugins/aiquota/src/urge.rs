//! What about an account asks to be seen, and which comes first: what is lost if nobody looks, before what is used up.

use crate::hub::State;
use crate::service::{Account, Limit, WEEK};

const HOUR: u64 = 60 * 60;
const DAY: u64 = 24 * HOUR;
/// A limit that starts anew this soon with this much left of it, in percent: that would be lost.
const SOON: u64 = DAY;
const MUCH: u8 = 30;
/// Of a limit that starts anew every few hours nothing worth telling is lost.
const LONG: u32 = WEEK;
/// Less than this is left of what there was, in percent.
const LITTLE: u8 = 20;

/// The first asks the most.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Urge {
    /// A reset card is over within a day. Seconds left.
    LastDay(u64),
    /// Much is left and it starts anew soon. Seconds until then.
    Unused(u64),
    /// Next to nothing is left. Percent.
    Low(u8),
    /// A reset card is over in some days, as many as the person wants to hear of. Seconds left.
    Card(u64),
}

/// The limit an account is told by.
pub fn first(state: &State, account: Account, now: u64) -> Option<&Limit> {
    state.kept.said.get(&account)?.first(now)
}

/// The one that ends it first: of those that do not start anew within hours, and the one it is told by, the one with the
/// least left. A month that is used up leaves nothing of a week.
pub fn scarce(state: &State, account: Account, now: u64) -> Option<&Limit> {
    let reading = state.kept.said.get(&account)?;
    let long = reading
        .limits(now)
        .into_iter()
        .filter(|l| l.minutes >= LONG);
    reading
        .first(now)
        .into_iter()
        .chain(long)
        .min_by_key(|l| l.left)
}

pub fn urge(state: &State, account: Account, now: u64) -> Option<Urge> {
    let reading = state.kept.said.get(&account)?;
    let days = u64::from(state.kept.remind.days);
    let card = reading.cards(now).first().and_then(|c| c.expires);
    let card = card.map(|e| e - now).filter(|left| *left <= days * DAY);
    let low = scarce(state, account, now).map(|l| l.left);
    let low = low.filter(|l| *l < LITTLE);
    let unused = first(state, account, now)
        .filter(|_| low.is_none())
        .filter(|l| l.minutes >= LONG && l.left >= MUCH)
        .and_then(|l| l.resets)
        .map(|r| r.saturating_sub(now))
        .filter(|left| *left <= SOON);
    let all = [
        card.filter(|left| *left <= DAY).map(Urge::LastDay),
        unused.map(Urge::Unused),
        low.map(Urge::Low),
        card.map(Urge::Card),
    ];
    all.into_iter().flatten().min()
}

/// The accounts of each service that has any: the one its ring in the input row is for, then the others, the nearest first.
/// Where none asks for anything it is the first, which is the one the program itself is signed in with.
pub fn stacks(state: &State, shown: &[Account], now: u64) -> Vec<(Account, Vec<Account>)> {
    let mut stacks: Vec<Vec<Account>> = Vec::new();
    for account in shown {
        match stacks.last_mut() {
            Some(stack) if stack[0].service == account.service => stack.push(*account),
            _ => stacks.push(vec![*account]),
        }
    }
    let order = |mut stack: Vec<Account>| {
        stack.sort_by_cached_key(|a| before(urge(state, *a, now)));
        let front = stack.remove(0);
        (front, stack)
    };
    stacks.into_iter().map(order).collect()
}

/// Those that ask for nothing come last.
fn before(urge: Option<Urge>) -> (bool, Option<Urge>) {
    (urge.is_none(), urge)
}

/// Large cards over small ones.
pub const LARGE: usize = 3;

/// Which accounts have the large cards where there are too many for all, and the others, each by how much it asks to be seen
/// and then by how little is left. The one the person `picked` is among the large ones, and so is the one with the least where
/// that is next to nothing.
pub fn large(
    state: &State,
    shown: &[Account],
    picked: Option<Account>,
    now: u64,
) -> (Vec<Account>, Vec<Account>) {
    let left = |a: &Account| scarce(state, *a, now).map(|l| l.left);
    let mut all = shown.to_vec();
    // Those nothing is known of are the last.
    all.sort_by_cached_key(|a| {
        let left = left(a);
        (before(urge(state, *a, now)), left.is_none(), left)
    });
    let low = |a: &Account| left(a).is_some_and(|l| l < LITTLE);
    let lowest = all.iter().copied().filter(low).min_by_key(left);
    let picked = picked.filter(|a| shown.contains(a));
    // What has a place anyway goes to the end of those that have one, or stays before it.
    for account in lowest.into_iter().chain(picked) {
        if let Some(at) = all
            .iter()
            .position(|a| *a == account)
            .filter(|k| *k >= LARGE)
        {
            all.remove(at);
            let to = if Some(account) == picked {
                0
            } else {
                LARGE - 1
            };
            all.insert(to, account);
        }
    }
    let rest = all.split_off(LARGE.min(all.len()));
    (all, rest)
}

/// Whether the ring of `front` in the input row says whose it is: before another takes its place, and as long as one does.
pub fn named(state: &State, front: Account, others: &[Account], now: u64) -> bool {
    let usual = others.iter().all(|a| front < *a);
    let half = scarce(state, front, now).is_some_and(|l| l.left <= 50);
    !others.is_empty() && (!usual || half || urge(state, front, now).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::{Card, Reading, Service};

    const NOW: u64 = 1_798_200_000;
    const WEEK: u32 = 10_080;

    fn of(service: Service, number: u8) -> Account {
        Account { service, number }
    }

    /// How much of its week an account has left, the hours until that starts anew, and the hours its card has.
    fn state(all: &[(Account, u8, u64, Option<u64>)]) -> State {
        let said = all.iter().map(|(account, left, hours, card)| {
            let card = card.map(|c| Card {
                id: None,
                expires: Some(NOW + c * HOUR),
            });
            let reading = Reading {
                at: NOW,
                limits: vec![Limit::new(WEEK, f64::from(*left), Some(NOW + hours * HOUR))],
                cards: card.into_iter().collect(),
                ..Reading::default()
            };
            (*account, reading)
        });
        let mut state = State::default();
        state.kept.said = said.collect();
        state
    }

    #[test]
    fn what_would_be_lost_comes_before_what_is_used_up() {
        let a = of(Service::ChatGpt, 1);
        let said = |left, hours, card| urge(&state(&[(a, left, hours, card)]), a, NOW);
        assert_eq!(said(64, 24, None), Some(Urge::Unused(DAY)));
        assert_eq!(said(30, 9, None), Some(Urge::Unused(9 * HOUR)));
        assert_eq!((said(29, 9, None), said(64, 25, None)), (None, None));
        assert_eq!(
            (said(19, 9, None), said(20, 90, None)),
            (Some(Urge::Low(19)), None)
        );
        assert_eq!(said(64, 9, Some(24)), Some(Urge::LastDay(DAY)));
        assert_eq!(said(64, 9, Some(48)), Some(Urge::Unused(9 * HOUR)));
        assert_eq!(said(12, 90, Some(48)), Some(Urge::Low(12)));
        assert_eq!(said(50, 90, Some(48)), Some(Urge::Card(2 * DAY)));
        assert_eq!(said(50, 90, Some(73)), None);
        // One that starts anew every few hours loses nothing.
        let mut hours = state(&[(a, 64, 2, None)]);
        hours.kept.said.get_mut(&a).unwrap().limits[0].minutes = 300;
        assert_eq!(urge(&hours, a, NOW), None);
        // Nobody wants to hear of cards.
        let mut quiet = state(&[(a, 50, 90, Some(2))]);
        quiet.kept.remind.days = 0;
        assert_eq!(urge(&quiet, a, NOW), None);
    }

    #[test]
    fn a_month_that_is_used_up_leaves_nothing_of_a_week() {
        let a = of(Service::OpenCode, 2);
        let mut state = state(&[(a, 64, 9, None)]);
        let mut month = |left| {
            let limits = &mut state.kept.said.get_mut(&a).unwrap().limits;
            limits.truncate(1);
            limits.push(Limit::new(43_200, left, Some(NOW + 90 * HOUR)));
            limits.push(Limit::new(300, 1.0, None));
            let told = first(&state, a, NOW).unwrap().minutes;
            (
                told,
                scarce(&state, a, NOW).unwrap().left,
                urge(&state, a, NOW),
            )
        };
        assert_eq!(month(80.0), (WEEK, 64, Some(Urge::Unused(9 * HOUR))));
        assert_eq!(month(12.0), (WEEK, 12, Some(Urge::Low(12))));
    }

    #[test]
    fn each_service_has_one_ring_and_the_one_that_asks_most_has_it() {
        let [claude, one, two, three, four] = [
            of(Service::Claude, 1),
            of(Service::ChatGpt, 1),
            of(Service::ChatGpt, 2),
            of(Service::ChatGpt, 3),
            of(Service::ChatGpt, 4),
        ];
        let shown = [claude, one, two, three, four];
        let quiet = [
            (claude, 32, 40, None),
            (one, 80, 90, None),
            (two, 58, 90, None),
            (three, 44, 90, None),
            (four, 71, 90, None),
        ];
        let calm = state(&quiet);
        let wanted = vec![(claude, vec![]), (one, vec![two, three, four])];
        assert_eq!(stacks(&calm, &shown, NOW), wanted);
        assert!(!named(&calm, one, &[two], NOW) && !named(&calm, claude, &[], NOW));
        assert!(named(&calm, three, &[four], NOW), "half of it is gone");
        assert!(named(&calm, four, &[one], NOW), "it is not the usual one");

        let mut all = quiet;
        (all[2].1, all[3].3, all[4].2) = (12, Some(20), 9);
        let busy = state(&all);
        assert_eq!(stacks(&busy, &shown, NOW)[1], (three, vec![four, two, one]));
    }

    #[test]
    fn the_large_cards_are_for_those_that_ask_and_one_is_for_the_lowest() {
        let all: Vec<_> = (1..=7).map(|n| of(Service::Antigravity, n)).collect();
        let numbers = |(large, rest): (Vec<Account>, Vec<Account>)| {
            [large, rest].map(|l| l.iter().map(|a| a.number).collect::<Vec<_>>())
        };
        let mut said: Vec<_> = all
            .iter()
            .map(|a| (*a, 90 - 5 * a.number, 90, None))
            .collect();
        let calm = state(&said);
        assert_eq!(
            numbers(large(&calm, &all, None, NOW)),
            [vec![7, 6, 5], vec![4, 3, 2, 1]]
        );
        let picked = large(&calm, &all, Some(all[1]), NOW);
        assert_eq!(numbers(picked), [vec![2, 7, 6], vec![5, 4, 3, 1]]);
        let picked = large(&calm, &all, Some(all[5]), NOW);
        assert_eq!(numbers(picked)[0], [7, 6, 5], "it has a large one");

        // Three start anew soon, and one is nearly used up.
        (said[0].2, said[1].2, said[2].2, said[3].1) = (5, 9, 20, 12);
        let busy = state(&said);
        assert_eq!(
            numbers(large(&busy, &all, None, NOW)),
            [vec![1, 2, 4], vec![3, 7, 6, 5]]
        );
        // Of one nothing is known.
        let some = state(&said[..6]);
        assert_eq!(numbers(large(&some, &all, None, NOW))[1].last(), Some(&7));
    }
}
