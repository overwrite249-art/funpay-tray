//! Two UI languages, chosen at runtime. Strings live next to where they are used.
use std::sync::atomic::{AtomicBool, Ordering};

static UK: AtomicBool = AtomicBool::new(false);

pub fn set_ukrainian(on: bool) {
    UK.store(on, Ordering::Relaxed);
}

pub fn is_ukrainian() -> bool {
    UK.load(Ordering::Relaxed)
}

/// `1 order`, `3 orders`; `1 замовлення`, `5 замовлень`.
pub fn orders(n: usize) -> String {
    let word = match (is_ukrainian(), n) {
        (true, n) => orders_uk(n),
        (false, 1) => "order",
        (false, _) => "orders",
    };
    format!("{n} {word}")
}

fn orders_uk(n: usize) -> &'static str {
    match (n % 10, n % 100) {
        (_, 11..=14) => "замовлень",
        (1..=4, _) => "замовлення",
        _ => "замовлень",
    }
}

/// `1 review`, `3 reviews`; `1 відгук`, `3 відгуки`, `5 відгуків`.
pub fn reviews(n: usize) -> String {
    let word = match (is_ukrainian(), n) {
        (true, n) => reviews_uk(n),
        (false, 1) => "review",
        (false, _) => "reviews",
    };
    format!("{n} {word}")
}

fn reviews_uk(n: usize) -> &'static str {
    match (n % 10, n % 100) {
        (_, 11..=14) => "відгуків",
        (1, _) => "відгук",
        (2..=4, _) => "відгуки",
        _ => "відгуків",
    }
}

/// Picks the English or the Ukrainian text.
#[inline]
pub fn t<'a>(en: &'a str, uk: &'a str) -> &'a str {
    if is_ukrainian() { uk } else { en }
}

#[cfg(test)]
mod tests {
    #[test]
    fn ukrainian_plurals() {
        for n in [1, 2, 4, 21, 24, 101] {
            assert_eq!(super::orders_uk(n), "замовлення", "{n}");
        }
        for n in [0, 5, 11, 12, 14, 20, 25, 111, 112] {
            assert_eq!(super::orders_uk(n), "замовлень", "{n}");
            assert_eq!(super::reviews_uk(n), "відгуків", "{n}");
        }
        assert_eq!([1, 21, 3, 1234].map(super::reviews_uk), ["відгук", "відгук", "відгуки", "відгуки"]);
    }
}
