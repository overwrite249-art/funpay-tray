use super::*;

// The markup is FunPay's own, shortened, with other names.
const TOP: &str = r##"<!DOCTYPE html><html lang="uk"><head><title>Предмети Dota 2 / FunPay</title><script>var a = "<div id='content'>";</script></head>
<body data-app-data='{"locale":"uk","csrf-token":"x1","userId":7}'><header id="header"><a href="/uk/">FunPay</a></header><section id="content-body">"##;
const END: &str = r##"</section><footer id="footer"><a href="https://funpay.com/uk/pages/cookiePolicy">Cookie</a></footer>
<div class="modal fade modal-cookie-consent"><form><input name="cc-option-analytics" type="checkbox"></form></div></body></html>"##;

fn page(content: &str, path: &str) -> Page {
    read(&format!("{TOP}{content}{END}"), path)
}

fn texts(p: &Page) -> String {
    p.blocks.iter().filter_map(|b| if let Block::Text(s) = b { Some(join(s)) } else { None }).collect::<Vec<_>>().join("|")
}

fn forms(p: &Page) -> Vec<&Form> {
    p.blocks.iter().filter_map(|b| if let Block::Form(f) = b { Some(f) } else { None }).collect()
}

fn table(p: &Page) -> &Table {
    p.blocks.iter().find_map(|b| if let Block::Table(t) = b { Some(t) } else { None }).unwrap()
}

fn field<'a>(f: &'a Form, name: &str) -> &'a Field {
    f.fields.iter().find(|x| x.name == name).unwrap_or_else(|| panic!("no {name}"))
}

const OFFER: &str = r##"<a href="https://funpay.com/uk/lots/offer?id=82790991" class="tc-item offer-promo" data-online="1" data-user="42" data-f-type="одежда" data-f-hero="vengeful spirit">
<div class="tc-desc"><div class="tc-desc-text">Crimson Reverie &amp; Co, Одежда</div></div><div class="tc-user"><div class="media media-user online style-circle"><div class="media-left"><div class="avatar-photo" tabindex="0" data-href="https://funpay.com/uk/users/42/" style="background-image: url(https://sfunpay.com/s/avatar/a.jpg);"></div></div>
<div class="media-body"><div class="media-user-name"> Seller1</div><div class="media-user-reviews"><div class="rating-stars rating-5"><i class="fas"></i></div><span class="rating-mini-count">572</span></div><div class="media-user-info">на сайті 2 роки</div></div></div></div>
<div class="tc-amount hidden-xxs">1</div><div class="tc-price" data-s="569.155893"><div>569.16 <span class="unit">€</span></div><div class="sc-offer-icons"><i class="promo-offer-icon"></i></div></div></a>"##;

fn section(rows: usize) -> String {
    let head = r##"<div class="content-lots content-lots-node" id="content"><h1>Предмети Dota 2</h1><div class="cd"><img src="https://sfunpay.com/s/file/a.jpg"></div>
<div class="counter-list counter-list-pills"><a class="counter-item" href="https://funpay.com/uk/lots/81/"><div class="inside"><div class="counter-param">Аккаунти</div><div class="counter-value">9899</div></div></a><a class="counter-item active" href="https://funpay.com/uk/lots/210/"><div class="counter-param">Предмети</div><div class="counter-value">20584</div></a></div>
<div class="chat hidden" data-name="game-41" data-id="3163049"><form action="https://funpay.com/uk/chat/message"><textarea name="content"></textarea></form></div>
<div class="showcase"><div class="offer-btn visible-xs"><a class="btn" href="https://funpay.com/uk/lots/210/trade">Продати предмети</a></div><div class="showcase-filters"><form action="javascript:void(0)"><div class="lot-fields" data-fields='[{"id":"type","type":5,"conditions":[]}]'><div class="form-group lot-field" data-id="type"><select class="form-control lot-field-input" name="f-type"><option value="">Тип предмета</option><option value="Одежда">Одежда</option></select></div></div>
<div class="form-group"><label class="form-control-box switch"><span>Лише продавці онлайн</span><span class="checkbox"><input class="showcase-filter-input" name="online" type="checkbox"/><i></i></span></label></div><div class="form-group has-feedback"><input class="form-control showcase-filter-text" name="desc" placeholder="Пошук за описом" type="text"/><span class="form-control-feedback"><i class="fa fa-search"></i></span></div></form></div>
<a class="btn btn-default" href="https://funpay.com/uk/lots/210/trade">Продати предмети</a>
<div class="tc showcase-table"><div class="tc-header"><div class="tc-desc">Опис</div><div class="tc-user"><span class="hidden-xs">Продавець</span></div><div class="tc-amount hidden-xxs sort">Наявність <i class="fa"></i></div><div class="tc-price sort">Ціна <i class="fa"></i></div></div>"##;
    format!("{head}{}</div><button class=\"btn lazyload-more\">Ще</button></div></div>", OFFER.repeat(rows))
}

#[test]
fn offers_of_a_section() {
    let p = page(&section(ROWS + 3), "lots/210/");
    assert_eq!((p.title.as_str(), p.chat.as_str(), &p.more), ("Предмети Dota 2", "game-41", &None));
    let link = |text: &str, to: &str, on| Link { text: text.into(), to: to.into(), on };
    assert_eq!(
        p.blocks[0],
        Block::Links(vec![link("Аккаунти 9899", "lots/81/", false), link("Предмети 20584", "lots/210/", true)])
    );
    assert_eq!(p.blocks[2], Block::Links(vec![link("Продати предмети", "lots/210/trade", false)]));
    assert_eq!(p.blocks.len(), 4);

    let f = forms(&p)[0];
    assert_eq!((f.action.as_str(), f.buttons.len(), f.fields.len()), ("", 0, 3));
    assert_eq!(field(f, "f-type").label, "Тип предмета");
    let online = field(f, "online");
    assert_eq!((online.label.as_str(), online.value.as_str(), online.on), ("Лише продавці онлайн", "1", false));
    assert_eq!(field(f, "desc").hint, "Пошук за описом");

    let t = table(&p);
    assert_eq!((t.head.join("|").as_str(), t.rows.len(), t.cut), ("Опис|Продавець|Наявність|Ціна", ROWS, 3));
    let r = &t.rows[0];
    assert_eq!((r.to.as_str(), r.cells[0].text.as_str()), ("lots/offer?id=82790991", "Crimson Reverie & Co, Одежда"));
    assert!(r.cells[1].online && r.cells[1].note.starts_with("5 ★, 572 ") && r.cells[1].note.ends_with("на сайті 2 роки"));
    assert_eq!((r.cells[1].text.as_str(), r.cells[1].picture.as_str()), ("Seller1", "https://sfunpay.com/s/avatar/a.jpg"));
    assert_eq!((r.cells[3].text.as_str(), r.cells[3].right), ("569.16 €", true));
    assert!(r.tags.contains(&("f-hero".into(), "vengeful spirit".into())) && r.tags.contains(&("online".into(), "1".into())));
}

#[test]
fn catalog_with_regions() {
    let p = page(
        r##"<div class="content-promo" id="content"><nav class="nav-abc"><ul class="nav"><li><a href="#letterA">A</a></li></ul></nav><div class="promo-game-list"><div class="promo-game-list-title" id="letterA">A</div>
<div class="promo-game-item"><div class="game-title" data-id="655"><a href="https://funpay.com/uk/lots/3037/">Acrobat</a></div><ul class="list-inline" data-id="655"><li><a href="https://funpay.com/uk/lots/3037/">Аккаунти</a></li> <li><a href="https://funpay.com/uk/lots/3038/">Підписка</a></li></ul></div>
<div class="promo-game-item"><div class="game-title" data-id="6"><a href="https://funpay.com/uk/chips/6/">Aion</a></div><div class="game-title hidden" data-id="24"><a href="https://funpay.com/uk/chips/26/">Aion</a></div><div class="btn-group" role="group"><button type="button" class="btn btn-primary" data-id="6">RU</button><button type="button" class="btn btn-gray" data-id="24">EU, NA</button></div>
<ul class="list-inline" data-id="6"><li><a href="https://funpay.com/uk/chips/6/">Кінари</a></li></ul><ul class="list-inline hidden" data-id="24"><li><a href="https://funpay.com/uk/chips/26/">Кінари</a></li> <li><a href="https://funpay.com/uk/lots/44/">Аккаунти</a></li></ul></div></div></div>"##,
        "",
    );
    assert_eq!(p.title, "Предмети Dota 2");
    assert_eq!(p.blocks[0], Block::Heading(2, "A".into()));
    let game = |b: &Block| match b {
        Block::Group(g) => match &g[..] {
            [Block::Heading(4, name), Block::Links(l)] => {
                (name.clone(), l.iter().map(|l| l.to.clone()).collect::<Vec<_>>().join(" "))
            }
            _ => panic!("{g:?}"),
        },
        _ => panic!("{b:?}"),
    };
    let games: Vec<_> = p.blocks[1..].iter().map(game).collect();
    let own = |a: &str, b: &str| (a.to_owned(), b.to_owned());
    assert_eq!(
        games,
        [own("Acrobat", "lots/3037/ lots/3038/"), own("Aion (RU)", "chips/6/"), own("Aion (EU, NA)", "chips/26/ lots/44/")]
    );
}

const REVIEW: &str = r##"<div class="review-container"><div class="review-item"><div class="review-item-row"><div class="review-compiled-review"><div class="review-item-user"><div class="review-item-photo"><a href="https://funpay.com/users/42/"><img src="/img/layout/avatar.png" alt=""></a></div>
<div class="review-item-rating pull-right hidden-xs"><div class="rating"><div class="rating4"></div></div></div><div class="media-user-name"><a href="https://funpay.com/users/42/">Buyer1</a></div><div class="review-item-order"><a href="https://funpay.com/orders/Z6ELKTKG/">Заказ
  #Z6ELKTKG</a></div><div class="review-item-date">У цьому місяці</div><div class="review-item-detail">Dota 2, 60 €</div><div class="review-item-rating visible-xs"><div class="rating"><div class="rating4"></div></div></div></div>
<div class="review-item-text"> всё отлично<br>
 спасибо </div></div></div><div class="review-item-row"><div class="h5">Ответ</div><div class="review-item-answer review-compiled-reply"><div>Обращайтесь</div></div></div></div></div>"##;
const RATING: &str = r##"<div class="param-item"><h5 class="text-bold">Рейтинг продавця</h5><div class="rating-value text-nowrap"><span class="big">2.8</span> <span>з 5</span></div><div class="rating-full"><div class="rating-full-item5"><div class="rating-mini"></div><div class="rating-progress"><div style="width: 79%;"></div></div></div><div class="rating-full-item1"><div class="rating-progress"><div style="width: 18%;"></div></div></div></div>
<div class="text-mini text-light mb5">501 відгук за 11 років</div><div class="dyn-table-filter reviews-filter"><a class="btn dropdown-toggle" data-toggle="dropdown" role="button"><span class="filter-text">Усі відгуки</span></a><ul class="dropdown-menu"><li><a data-value="" href="javascript:void(0)">Усі відгуки</a></li><li><a data-value="1" href="javascript:void(0)"><span class="review-rating"><div class="rating"><div class="rating1"></div></div></span></a></li></ul></div></div>"##;
const MORE: &str = r##"<form action="https://funpay.com/uk/users/reviews" class="dyn-table-form" method="post"><input name="user_id" type="hidden" value="42"/><input name="continue" type="hidden" value="Jl="/><input name="filter" type="hidden" value=""/></form><button class="btn dyn-table-continue" type="button">Показати ще відгуки</button>"##;

#[test]
fn offer_with_the_form_to_buy_it() {
    let p = page(
        &format!(
            r##"<div class="content-lots content-lots-offer" id="content"><div class="back-link"><a class="js-back-link" href="https://funpay.com/uk/lots/210/"><i class="fa"></i><span class="inside">Предмети Dota 2</span></a></div><h1>Оформлення замовлення</h1>
<div class="param-item"><h5>Герой</h5><div class="text-bold">Axe</div></div><div class="param-item"><h5>Докладний опис</h5><div>Рядок<br/>Два</div></div><div class="param-item"><h5>Зображення</h5><div><ul class="attachments-list"><li class="attachments-item"><a class="attachments-thumb" href="https://sfunpay.com/s/offer/b.jpg" style="background-image: url(https://sfunpay.com/s/offer/s.jpg);"></a></li></ul></div></div>
<div class="chat chat-float" data-offer="lot:82790991" data-seller="42"><div class="chat-header"><div class="media media-user online"><div class="media-left"><a href="https://funpay.com/uk/users/42/"><img src="https://sfunpay.com/s/avatar/a.jpg"/></a></div><div class="media-body"><div class="media-user-name"><a href="https://funpay.com/uk/users/42/">Seller1</a></div><div class="media-user-status">Онлайн</div></div></div></div><div class="chat-form"><form action="https://funpay.com/uk/chat/message" method="post"><textarea name="content"></textarea></form></div></div>
<form action="https://funpay.com/uk/orders/new" method="post"><input name="csrf_token" type="hidden" value="8xg8"/><input name="preview" type="hidden" value="1"/><input name="offer_id" type="hidden" value="82790991"/><div class="form-group hidden"><input autocomplete="username" name="username" type="text" value=""/></div>
<div class="form-group"><label class="control-label payment-method">Спосіб оплати<span></span></label><select class="selectpicker" data-balance-total-eur="0" data-balance-total-rub="12.5" data-balance-unit-rub="₽" name="method"><option class="hidden" data-content='&lt;span class="payment"&gt;&lt;span class="payment-title"&gt;Не вибрано&lt;/span&gt;&lt;span class="payment-value"&gt;від 569.16 €&lt;/span&gt;&lt;/span&gt;' value="0"> </option><option data-content='&lt;span class="payment"&gt;&lt;span class="payment-logo payment-method-20"&gt;&lt;/span&gt;&lt;span class="payment-title"&gt;Apple Pay&lt;/span&gt;&lt;span class="payment-value"&gt;613.47 $&lt;/span&gt;&lt;/span&gt;' value="20">Apple Pay</option></select></div>
<div class="form-group"><label class="control-label">Посилання на обмін</label><input class="form-control" name="player" type="text"/></div><div class="js-order-prices hidden"><h5>З балансу спишеться</h5></div><div class="form-group"><button class="btn btn-primary btn-block" type="submit">Купити</button><p class="help-block">Продавець зачекає на гроші.</p></div></form><hr/>
<div class="review-list">{RATING}<div class="dyn-table"><div class="dyn-table-body">{REVIEW}</div></div>{MORE}</div></div>"##
        ),
        "lots/offer?id=82790991",
    );
    assert_eq!((p.title.as_str(), p.chat.as_str()), ("Оформлення замовлення", "users-7-42"));
    let param = |n: usize| match &p.blocks[n] {
        Block::Param(l, v) => (l.clone(), join(v)),
        b => panic!("{b:?}"),
    };
    assert_eq!((param(1), param(2)), (("Герой".into(), "Axe".into()), ("Докладний опис".into(), "Рядок\nДва".into())));
    assert_eq!(p.blocks[4], Block::Image("https://sfunpay.com/s/offer/s.jpg".into(), "https://sfunpay.com/s/offer/b.jpg".into()));
    assert_eq!((param(5).1.as_str(), param(6).1.as_str()), ("Seller1, Онлайн", "від 569.16 €"));

    let f = forms(&p)[0];
    assert_eq!((f.action.as_str(), f.get), ("orders/new", false));
    assert_eq!((field(f, "csrf_token").value.as_str(), &field(f, "username").kind), ("", &FieldKind::Hidden));
    let ways = [("0", "Не вибрано: від 569.16 €"), ("20", "Apple Pay: 613.47 $")].map(|(a, b)| (a.to_owned(), b.to_owned()));
    let method = field(f, "method");
    assert_eq!((method.label.as_str(), &method.kind), ("Спосіб оплати", &FieldKind::Choice(ways.to_vec())));
    assert!(method.help.ends_with(": 12.5 ₽"));
    assert_eq!((f.buttons.len(), f.buttons[0].text.as_str(), f.buttons[0].main), (1, "Купити", true));
    assert!(!f.buttons[0].sure.is_empty() && texts(&p).contains("Продавець зачекає на гроші."));

    // The filter starts the reviews from the beginning.
    let filter = forms(&p)[1];
    assert_eq!((filter.action.as_str(), field(filter, "continue").value.as_str()), ("users/reviews", ""));
    assert!(matches!(&field(filter, "filter").kind, FieldKind::Choice(o) if o[1] == ("1".into(), "1 ★".into())));
    let more = p.more.as_ref().unwrap();
    assert_eq!((field(more, "continue").value.as_str(), more.buttons[0].text.as_str()), ("Jl=", "Показати ще відгуки"));
}

#[test]
fn profile_with_reviews() {
    let p = page(
        &format!(
            r##"<div class="content-users" id="content"><div class="avatar"><div class="avatar-photo" style="background-image: url(https://sfunpay.com/s/avatar/a.jpg);"></div></div><h1 class="offline"><span class="mr4">Seller1</span> <small class="user-badges"><span class="label label-success">підтримка</span></small> <span class="media-user-status"> Був сьогодні<br/> </span></h1>{RATING}
<h5>Пропозиції</h5><div class="offer-list-title"><h3><a href="https://funpay.com/uk/lots/452/">Предмети Інші ігри</a></h3></div><div class="tc"><div class="tc-header"><div class="tc-server hidden-xs">Гра</div><div class="tc-desc">Опис</div><div class="tc-price">Ціна</div></div><a class="tc-item" href="https://funpay.com/uk/lots/offer?id=24"><div class="tc-server hidden-xs">[Інше]</div><div class="tc-desc"><div class="tc-visible-inside"><div class="tc-server-inside">[Інше]</div></div><div class="tc-desc-text">Test</div></div><div class="tc-price" data-s="0.1">0.133 €</div></a></div>
<div class="dyn-table">{REVIEW}</div>{MORE}<div class="chat"><div class="chat-header"><div class="media-user-name"><a href="https://funpay.com/uk/users/42/">Seller1</a></div></div></div></div>"##
        ),
        "users/42/",
    );
    assert_eq!((p.title.as_str(), p.chat.as_str()), ("Seller1", "users-7-42"));
    assert!(texts(&p).starts_with("підтримка Був сьогодні|5 ★ 79%   1 ★ 18%"));
    assert!(
        p.blocks
            .iter()
            .any(|b| matches!(b, Block::Param(l, v) if l == "Рейтинг продавця" && join(v) == "2.8 з 5, 501 відгук за 11 років"))
    );
    assert!(!p.blocks.iter().any(|b| matches!(b, Block::Param(_, v) if join(v).starts_with("Seller1"))));
    let row: Vec<&str> = table(&p).rows[0].cells.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(row, ["[Інше]", "Test", "0.133 €"]);
    let Some(Block::Group(g)) = p.blocks.last() else { panic!("{:?}", p.blocks.last()) };
    let line = |n: usize| if let Block::Text(s) = &g[n] { join(s) } else { panic!("{:?}", g[n]) };
    assert_eq!((line(0).as_str(), &g[1]), ("Buyer1  Заказ #Z6ELKTKG", &Block::Stars(4)));
    assert_eq!((line(2).as_str(), line(3).as_str()), ("У цьому місяці · Dota 2, 60 €", "всё отлично\nспасибо"));
    assert!(line(4).ends_with(": Обращайтесь"));
}

#[test]
fn rules_with_several_headings_in_one_table() {
    let p = page(
        r##"<div id="content"><div class="page-content-full"><h1 class="page-header">Правила</h1><h2>1. Загальні</h2><table class="table table-site-rules"><thead><tr><th><br/></th><th>Санкції</th></tr></thead><tbody><tr><td>1.1. Дія</td><td>Блокування.</td></tr></tbody><thead><tr><th>3.2. Валюта</th><th><br/></th></tr></thead><tbody><tr><td>3.2.1. Умова</td><td>Повернення.</td></tr></tbody></table>
<p>Подайте <a href="https://support.funpay.com/tickets/new">заявку</a> або <b>зачекайте</b>, <a href="javascript:void(0)">тут</a>.</p><ul><li>Один</li><li>Два <a href="/uk/trade/info#x">далі</a></li></ul></div></div>"##,
        "pages/rules",
    );
    assert_eq!(p.title, "Правила");
    let heads: Vec<_> =
        p.blocks.iter().filter_map(|b| if let Block::Table(t) = b { Some(t.head.join("|")) } else { None }).collect();
    assert_eq!(heads, ["|Санкції", "3.2. Валюта|"]);
    let span = |text: &str, bold: bool, link: &str| Span { text: text.into(), bold, link: link.into(), ..Span::default() };
    let line = vec![
        span("Подайте ", false, ""),
        span("заявку", false, "https://support.funpay.com/tickets/new"),
        span(" або ", false, ""),
        span("зачекайте", true, ""),
        span(", тут.", false, ""),
    ];
    assert!(p.blocks.contains(&Block::Text(line)));
    assert!(p.blocks.contains(&Block::Text(vec![span("• Два ", false, ""), span("далі", false, "trade/info")])));
}

#[test]
fn offer_editor() {
    let p = page(
        r##"<div class="content-lots content-lots-offeredit" id="content"><h1>Редагування пропозиції</h1><form action="https://funpay.com/uk/lots/offerSave" class="form-offer-editor" method="post">
<input type="hidden" name="csrf_token" value="abc"><input type="hidden" name="offer_id" value="55"><input type="hidden" name="node_id" value="210"><input type="hidden" name="deleted" value="">
<div class="lot-fields" data-fields='[{"id":"type","type":5,"conditions":[]},{"id":"hero","type":5,"conditions":[{"id":"type","value":["Одежда","Курьеры"]}]},{"id":"odd","type":1,"conditions":["?"]}]'>
<div class="form-group lot-field" data-id="type"><label class="control-label">Тип предмета</label><select class="lot-field-input" name="fields[type]"><option value=""></option><option value="Одежда" selected>Одежда</option></select></div>
<div class="form-group lot-field hidden" data-id="hero"><label class="control-label">Герой</label><select class="lot-field-input" name="fields[hero]"><option value="Axe">Axe</option></select></div>
<div class="form-group lot-field hidden" data-id="odd"><label class="control-label">Інше</label><input name="fields[odd]" class="lot-field-input"></div>
<ul class="nav nav-tabs"><li class="active"><a href="#ru" data-toggle="tab">Російська</a></li><li><a href="#en" data-toggle="tab">Англійська</a></li></ul>
<div class="lot-field" data-id="summary"><div class="form-group" data-locale="ru"><label class="control-label">Короткий опис</label><input type="text" name="fields[summary][ru]" value="Меч &quot;А&quot;"><p class="help-block">До 100 символів</p></div><div class="form-group hidden" data-locale="en"><label class="control-label">Короткий опис</label><input type="text" name="fields[summary][en]" value=""></div></div>
<div class="form-group"><label>Докладний опис</label><textarea name="fields[desc][ru]">
Рядок 1
&lt;b&gt;</textarea></div>
<div class="form-group"><label>Зображення</label><div class="attachments-box"><ul class="attachments-list"><li class="attachments-item" data-file-id="901"></li></ul></div><input type="hidden" name="fields[images]" value="901,902"></div></div>
<div class="form-group hidden"><label>Товари</label><textarea name="secrets"></textarea></div><div class="form-group has-feedback"><label>Ціна</label><input type="text" name="price" value="10.5"><span class="form-control-feedback">₴</span></div>
<div class="checkbox"><label><input type="checkbox" name="active" checked><i></i>Активна</label></div><button type="submit" class="btn btn-primary">Зберегти</button><button type="button" class="btn js-btn-delete">Видалити</button></form></div>"##,
        "lots/offerEdit?offer=55",
    );
    let f = forms(&p)[0];
    assert_eq!((f.action.as_str(), f.fields.len()), ("lots/offerSave", 14));
    assert_eq!(field(f, "fields[type]").value, "Одежда");
    assert_eq!(field(f, "fields[hero]").needs, Some(("fields[type]".into(), vec!["Одежда".into(), "Курьеры".into()])));
    // An unclear condition must not hide anything.
    assert_eq!((&field(f, "fields[odd]").needs, &field(f, "fields[odd]").kind), (&None, &FieldKind::Line));
    let ru = field(f, "fields[summary][ru]");
    assert_eq!((ru.label.as_str(), ru.value.as_str(), ru.help.as_str()), ("Короткий опис (RU)", "Меч \"А\"", "До 100 символів"));
    assert_eq!(field(f, "fields[summary][en]").label, "Короткий опис (EN)");
    let desc = field(f, "fields[desc][ru]");
    assert_eq!((desc.value.as_str(), &desc.kind), ("Рядок 1\n<b>", &FieldKind::Long));
    let pictures = field(f, "fields[images]");
    assert_eq!((pictures.value.as_str(), &pictures.kind), ("901,902", &FieldKind::Picture("file/addOfferImage".into())));
    assert_eq!((field(f, "price").label.as_str(), &field(f, "secrets").kind), ("Ціна, ₴", &FieldKind::Long));
    assert!(field(f, "active").on && field(f, "active").value == "on");
    assert!(f.buttons[0].main && f.buttons[0].text == "Зберегти");
    assert_eq!((f.buttons[1].name.as_str(), f.buttons[1].value.as_str(), f.buttons[1].sure.is_empty()), ("deleted", "1", false));
}

#[test]
fn conditions_in_every_likely_form() {
    let of = |s: &str| needs(&serde_json::from_str(s).unwrap(), &|id| Some(format!("fields[{id}]")));
    let one = Some(("fields[a]".to_owned(), vec!["1".to_owned(), "2".to_owned()]));
    assert_eq!(of(r#"[{"id":"a","value":"1"},{"id":"a","value":2}]"#), one);
    assert_eq!(of(r#"[{"field":"a","values":["1","2"]}]"#), one);
    assert_eq!(of(r#"{"a":["1","2"]}"#), one);
    assert_eq!(of(r#"[["a",["1","2"]]]"#), one);
    assert_eq!((of("[]"), of("null"), of(r#"[{"id":"a","value":1},{"id":"b","value":1}]"#)), (None, None, None));
}

#[test]
fn settings_and_their_buttons() {
    let p = page(
        r##"<div class="content-account-settings" id="content"><form method="post"><div class="form-group"><label for="em">Пошта</label><input id="em" name="email" value="a@b.c" disabled></div><div class="form-group"><label>Хто бачить</label><div class="radio"><label><input type="radio" name="see" value="1"> Усі</label></div><div class="radio"><label><input type="radio" name="see" value="2" checked> Ніхто</label></div></div><button class="btn btn-primary">Зберегти</button></form>
<table><tr><td>Telegram</td><td><button type="button" class="btn btn-gray btn-notice-channel" data-channel="3" data-active="0">Увімкнути</button></td></tr></table>
<div class="trade-lock-setting-box" data-user="7"><h4>Обмін</h4><div class="megaswitch"><div class="megaswitch-radio" data-value="0">Ні</div><div class="megaswitch-radio active" data-value="1">Так</div></div></div>
<a href="javascript:void(0)" class="form-ajax-simple" data-action="https://funpay.com/chat/mute" data-fields="{&quot;node_id&quot;:41,&quot;mute&quot;:1}">Заблокувати</a></div>
<div class="modal"><div class="modal-body"><form action="/uk/orders/refund" method="post"><input type="hidden" name="id" value="ABCD1234"><button type="submit">Повернути гроші</button></form></div></div>"##,
        "account/settings",
    );
    let f = forms(&p);
    assert_eq!(
        f.iter().map(|f| f.action.as_str()).collect::<Vec<_>>(),
        ["account/settings", "account/noticeChannel", "trade/tradeLockSettings", "chat/mute", "orders/refund"]
    );
    assert!(f[0].fields[0].locked && f[0].fields[0].name.is_empty() && f[0].fields[0].label == "Пошта");
    let see = field(f[0], "see");
    assert_eq!((see.label.as_str(), see.value.as_str()), ("Хто бачить", "2"));
    assert_eq!(see.kind, FieldKind::Choice(vec![("1".into(), "Усі".into()), ("2".into(), "Ніхто".into())]));
    assert_eq!(
        (f[1].title.as_str(), field(f[1], "channel").value.as_str(), field(f[1], "active").value.as_str()),
        ("Telegram", "3", "true")
    );
    assert_eq!((field(f[2], "userId").value.as_str(), field(f[2], "mode").value.as_str()), ("7", "1"));
    assert_eq!((field(f[3], "node_id").value.as_str(), f[3].buttons[0].text.as_str()), ("41", "Заблокувати"));
    assert!(!f[4].buttons[0].sure.is_empty());
}

#[test]
fn withdrawal_from_the_data_of_the_script() {
    let data = r#"{"currencies":{"rub":{"name":"Рублі","channels":[{"extCurrency":"card","name":"Картка","feeInfo":"3%"},{"extCurrency":"fps","name":"СБП"}]},"usd":{"name":"Долари","channels":[]}},"extCurrencies":{"card":{"walletName":"Номер картки","wallets":["4111"]},"fps":{"walletName":"Телефон"}}}"#;
    let p = page(
        &format!(
            r##"<div id="content"><div class="withdraw-box" data-data="{}"><form action="https://funpay.com/uk/withdraw/withdraw" method="post"><input type="hidden" name="csrf_token"><input type="hidden" name="preview" value="1"><select name="currency_id"><option value="rub"></option></select><select name="ext_currency_id"></select><input name="wallet"><input name="amount_int"><input name="amount_ext"></form></div></div>"##,
            data.replace('"', "&quot;")
        ),
        "account/balance",
    );
    let f = forms(&p)[0];
    assert_eq!((f.action.as_str(), field(f, "currency_id").value.as_str()), ("withdraw/withdraw", "rub"));
    let wallets: Vec<&Field> = f.fields.iter().filter(|f| f.name == "wallet").collect();
    assert_eq!((wallets.len(), wallets[0].value.as_str()), (2, "4111"));
    assert_eq!(wallets[1].needs, Some(("ext_currency_id".into(), vec!["fps".into()])));
    // Checking first, and only the second button takes the money.
    assert_eq!(f.buttons.iter().map(|b| (b.value.as_str(), b.sure.is_empty())).collect::<Vec<_>>(), [("1", true), ("", false)]);
    assert!(f.fields.iter().all(|f| f.name != "preview" && f.name != "amount_ext"));
}

#[test]
fn answers() {
    let a = answer(
        r#"{"error":true,"msg":"Не вийшло &amp; все","errors":[["price","Замала ціна"],[null,"Інше"]]}"#,
        "lots/offerSave",
    );
    assert_eq!((a.error.as_str(), a.errors[0].1.as_str(), a.errors[1].0.as_str()), ("Не вийшло & все", "Замала ціна", ""));
    assert!(!answer(r#"{"error":0,"errors":[["a","b"]]}"#, "x").error.is_empty());
    assert_eq!(answer(r#"{"error":"Ні","url":null}"#, "x").error, "Ні");
    assert_eq!(
        answer(r#"{"msg":"Збережено","error":false,"url":"https:\/\/funpay.com\/uk\/lots\/210\/trade"}"#, "x"),
        Posted { message: "Збережено".into(), to: "lots/210/trade".into(), ..Posted::default() }
    );
    assert_eq!(answer(r#"{"url":"https://pay.example/x?a=1"}"#, "x").to, "https://pay.example/x?a=1");
    assert_eq!(answer(r#"{"url":"https://funpay.com/"}"#, "x").to, "https://funpay.com/");
    assert_eq!(answer(r#"{"url":"javascript:alert(1)"}"#, "x").to, "");
    // The buy form is checked first and then sent as a page.
    assert!(answer("{}", "orders/new").again && !answer("{}", "x").again);
    assert!(!answer(r#"{"error":true}"#, "orders/new").again && !answer(r#"{"url":"/orders/A/"}"#, "orders/new").again);

    let html = r#"<div class="modal fade"><div class="modal-header"><h4 class="modal-title">Чек</h4></div><div class="modal-body"><p>Сума: 5 ₴</p></div></div>"#;
    let p = answer(&serde_json::json!({ "modal": html }).to_string(), "x").page.unwrap();
    assert_eq!((p.title.as_str(), p.blocks), ("Чек", vec![Block::Text(plain("Сума: 5 ₴"))]));

    let pay =
        |to: &str| format!(r#"<form action="{to}" method="post"><input type="hidden" name="sum" value="5 &amp; 6"></form>"#);
    let form = answer(&serde_json::json!({ "form": pay("https://pay.example/go") }).to_string(), "x").pay.unwrap();
    assert_eq!((form.action.as_str(), form.get, form.fields[0].value.as_str()), ("https://pay.example/go", false, "5 & 6"));
    for bad in ["http://pay.example/go", "javascript:x", "/orders/new"] {
        assert_eq!(answer(&serde_json::json!({ "form": pay(bad) }).to_string(), "x").pay, None);
    }

    // Further rows come as bare HTML.
    let rows = answer(
        &format!(r#"<div class="dyn-table-body">{OFFER}{OFFER}</div><input name="continue" value="N2">"#),
        "users/reviews",
    )
    .page
    .unwrap();
    assert_eq!((table(&rows).rows.len(), rows.more.unwrap().fields[0].value.as_str()), (2, "N2"));
    assert_eq!(answer("", "x"), Posted::default());
}

#[test]
fn survives_garbage() {
    let whole = format!("{TOP}{}{REVIEW}{RATING}{MORE}{END}", section(2));
    for (i, _) in whole.char_indices().step_by(7) {
        read(&whole[..i], "x");
        answer(&whole[i..], "x");
    }
    for s in [
        "{",
        "{}",
        "[]",
        "null",
        "{\"content\":\"{\"}",
        "<form><input type=radio><select><option></form>",
        "<h1><h1><ul><li><table><tr>",
    ] {
        read(s, "");
        answer(s, "");
    }
}

/// `PAGES=/folder cargo test --release timing -- --ignored --nocapture`
#[test]
#[ignore]
fn timing() {
    for file in std::fs::read_dir(std::env::var("PAGES").unwrap()).unwrap().flatten() {
        let Ok(html) = std::fs::read_to_string(file.path()) else { continue };
        let at = std::time::Instant::now();
        let p = read(&html, "x");
        let size = serde_json::to_string(&p).unwrap().len();
        println!(
            "{:?}: {:?}, {} KB to {} KB, {} blocks",
            file.file_name(),
            at.elapsed(),
            html.len() / 1024,
            size / 1024,
            p.blocks.len()
        );
    }
}
