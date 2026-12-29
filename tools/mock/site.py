"""Pretend FunPay pages for the app's site part, used by mock_funpay.py.

The markup is that of the real pages; what they say is made up. A price of 13
in the settings, or the player name `bad`, is refused, so errors can be seen.
"""
import urllib.parse as up
from html import escape

U = "https://funpay.com/uk/"
PEOPLE = ["Marta_K", "nightfox", "BladeRunner", "Іванка", "gg_wp_2009", "Tetiana.S", "xX_Trader_Xx", "pesto", "R1dge", "lunapark"]


def page(title, body, kind="misc"):
    return (f'<!doctype html><html><head><title>{title} / FunPay</title></head><body data-app-data="{{&quot;userId&quot;:7,&quot;csrf-token&quot;:&quot;x&quot;}}">'
            f'<header><div class="user-link-name">Maksym</div></header><div id="content" class="content-{kind}"><div class="container">{body}</div></div></body></html>')


def head(title):
    return f'<div class="page-header"><h1>{title}</h1></div>'


def home():
    names = ["Abyss of Dungeons", "Apex Legends", "Black Desert", "Counter-Strike 2", "Diablo IV", "Dota 2", "Escape from Tarkov", "Fortnite", "Genshin Impact", "Lineage 2",
             "Minecraft", "New World", "Path of Exile", "Roblox", "Rust", "Steam", "Telegram", "Valorant", "World of Tanks", "World of Warcraft"]
    sections = ["Предмети", "Аккаунти", "Послуги", "Ключі", "Донат", "Бустінг", "Навчання", "Офлайн активації", "Прокачка", "Рейдові боси", "Інше"]
    out = []
    for i in range(942):
        name = names[i % 20] + (f" {i // 20 + 1}" if i >= 20 else "")
        count = 11 if i % 20 == 19 else 2 + i % 4
        links = "".join(f'<li><a href="{U}{"chips" if n == 0 and i % 7 == 0 else "lots"}/{210 + i * 12 + n}/">{sections[n]}</a></li>' for n in range(count))
        out.append(f'<div class="col-md-3 col-xs-6"><div class="promo-game-item"><div class="game-title" data-id="{i}"><a href="{U}lots/{210 + i * 12}/">{name}</a></div>'
                   f'<ul class="list-inline" data-id="{i}">{links}</ul></div></div>')
    return page("FunPay", '<div class="promo-game-list"><div class="promo-game-list-title" id="letterA">A</div><div class="row row-10 flex">' + "".join(out) + "</div></div>", "index")


def stars(n):
    return f'<div class="rating-stars rating-{n}">' + '<i class="fas"></i>' * n + "</div>"


def person(i):
    return (f'<div class="media media-user {"online" if i % 3 else ""} style-circle"><div class="media-left"><div class="avatar-photo" data-href="{U}users/{42 + i % 10}/" style="background-image: url(/img/layout/avatar.png);"></div></div>'
            f'<div class="media-body"><div class="media-user-name">{PEOPLE[i % 10]}</div><div class="media-user-reviews">{stars(4 + i % 2)}<span class="rating-mini-count">{i * 37 % 900}</span></div>'
            f'<div class="media-user-info">на сайті {1 + i % 9} років</div></div></div>')


def lots():
    kinds, heroes, rare = ["Одежда", "Курьеры", "Варды"], ["Abaddon", "Axe", "Pudge", "Vengeful Spirit"] + [f"Герой {i}" for i in range(20)], ["Common", "Rare", "Immortal"]
    select = lambda name, title, items: (f'<div class="form-group lot-field" data-id="{name}"><select class="form-control lot-field-input" name="f-{name}"><option value="">{title}</option>'
                                         + "".join(f'<option value="{x}">{x}</option>' for x in items) + "</select></div>")
    rows = []
    for i in range(430):
        k, h, r = kinds[i % 3], heroes[i * 7 % 24], rare[i % 3]
        words = f"{h} Reverie {i} | Продам будь-який предмет, обмін без затримок, гарантія на весь сезон, пишіть у чат" if i % 5 else f"{h} set {i}"
        rows.append(f'<a class="tc-item" data-f-hero="{h.lower()}" data-f-rare="{r.lower()}" data-f-type="{k.lower()}" data-online="{1 if i % 3 else ""}" data-user="{42 + i % 10}" href="{U}lots/offer?id={5000 + i}">'
                    f'<div class="tc-desc"><div class="tc-desc-text">{words}, {k}, {h}, {r}</div></div><div class="tc-user">{person(i)}</div>'
                    f'<div class="tc-amount hidden-xxs">{"" if i % 4 else f"{1000 + i * 131:,}".replace(",", " ")}</div><div class="tc-price" data-s="{i}"><div>{(i * 7919 % 9000) / 7:.2f} <span class="unit">₴</span></div></div></a>')
    body = (head("Предмети Dota 2") + '<div class="counter-list"><a class="counter-item active" href="' + U + 'lots/210/"><div class="counter-param">Предмети</div><div class="counter-value">430</div></a>'
            f'<a class="counter-item" href="{U}lots/81/"><div class="counter-param">Аккаунти</div><div class="counter-value">1 204</div></a><a class="counter-item" href="{U}lots/211/"><div class="counter-param">Послуги</div><div class="counter-value">77</div></a></div>'
            '<div class="showcase-filters"><form action="javascript:void(0)" class="form-inline"><div class="lot-fields" data-fields="[]">'
            + select("type", "Тип предмета", kinds) + select("hero", "Герой", heroes) + select("rare", "Раритетність", rare) +
            '</div><div class="form-group"><label class="form-control-box switch"><span>Лише продавці онлайн</span><span class="checkbox checkbox-switch pull-right"><input class="showcase-filter-input" name="online" type="checkbox"/><i></i></span></label></div>'
            '<div class="form-group has-feedback"><input class="form-control showcase-filter-text" data-target=".tc-desc-text" name="desc" placeholder="Пошук за описом" type="text"/></div></form></div>'
            '<div class="tc table-hover showcase-table tc-sortable"><div class="tc-header"><div class="tc-desc">Опис</div><div class="tc-user"><span class="hidden-xs">Продавець</span></div>'
            '<div class="tc-amount hidden-xxs sort">Наявність</div><div class="tc-price sort">Ціна</div></div>' + "".join(rows) + "</div>")
    return page("Предмети Dota 2", body, "lots")


def offer(port):
    param = lambda k, v: f'<div class="param-item"><h5>{k}</h5><div>{v}</div></div>'
    pay = "".join(f'<option data-content="&lt;span class=&quot;payment&quot;&gt;&lt;span class=&quot;payment-title&quot;&gt;{n}&lt;/span&gt;&lt;span class=&quot;payment-value&quot;&gt;{v}&lt;/span&gt;&lt;/span&gt;" value="{i}">{n}</option>'
                  for i, n, v in [(35, "Банківська картка", "613.47 ₴"), (18, "Google Pay", "613.47 ₴"), (20, "Apple Pay", "613.47 ₴"), (9, "USDT TRC20", "14.20 $")])
    pics = "".join(f'<li class="attachments-item"><a class="attachments-thumb" href="http://127.0.0.1:{port}/pic/{w}x{h}.png" style="background-image: url(http://127.0.0.1:{port}/pic/{w}x{h}.png);"></a></li>' for w, h in [(400, 250), (300, 300), (500, 200)])
    return page("Оформлення замовлення", head("Оформлення замовлення") + param("Тип предмета", "<b>Одежда</b>") + param("Герой", "<b>Vengeful Spirit</b>") + param("Короткий опис", "Crimson Mournful Reverie | Продам будь-який предмет")
                + param("Докладний опис", "Передача одразу після оплати.<br>Обмін через Steam, без затримок і передплат. Якщо щось не так, напишіть мені в чат, усе вирішимо; "
                        f'правила обміну описані <a href="{U}trade/info">тут</a>, а мій канал <a href="https://t.me/example">ось тут</a>.')
                + param("Зображення", f'<ul class="attachments-list">{pics}</ul>') +
                f'<div class="chat chat-float" data-offer="lot:5001" data-seller="99"><div class="chat-header"><div class="media media-user online"><div class="media-body"><div class="media-user-name"><a href="{U}users/99/">ilushe4kaaa</a></div><div class="media-user-status">Онлайн</div></div></div></div></div>'
                f'<form action="{U}orders/new" method="post"><input name="csrf_token" type="hidden" value="x"/><input name="type" type="hidden" value="lot"/><input name="preview" type="hidden" value="1"/><input name="offer_id" type="hidden" value="5001"/>'
                f'<div class="form-group"><label class="control-label">Спосіб оплати</label><select class="form-control input-lg selectpicker" name="method">{pay}</select></div>'
                '<div class="form-group"><label class="control-label">Посилання на обмін у Steam</label><input class="form-control" name="player" type="text"/></div>'
                '<div class="form-group"><button class="btn btn-primary btn-block" type="submit">Купити</button><p class="help-block">Продавець не зможе отримати оплату, доки ви не підтвердите виконання замовлення.</p></div></form>', "lots-offer")


def settings(port):
    zones = "".join(f'<option value="{i}" {"selected" if i == 3 else ""}>(UTC{i:+d}) Місто {i}</option>' for i in range(-11, 13))
    return page("Налаштування", head("Налаштування") + '<ul class="nav nav-tabs"><li class="active"><a href="' + U + 'account/settings">Профіль</a></li><li><a href="' + U + 'account/notices">Сповіщення</a></li><li><a href="' + U + 'account/balance">Фінанси</a></li></ul>'
                '' f'<div class="avatar-photo js-edit-avatar" style="background-image: url(http://127.0.0.1:{port}/pic/90x90.png);"></div><div class="modal avatar-editor"><div class="avatar-editor-container"></div></div>'
                '<div class="alert alert-info">Двофакторна автентифікація вимкнена. Увімкніть її, щоб захистити гроші на балансі.</div><div class="alert alert-danger">Телефон не підтверджено.</div>'
                f'<form action="{U}account/settings" method="post" class="form-ajax-simple"><input type="hidden" name="csrf_token" value="x">'
                '<div class="form-group"><label class="control-label">Ім\'я користувача</label><input class="form-control" name="username" value="Maksym" readonly><p class="help-block">Змінити можна раз на місяць.</p></div>'
                '<div class="form-group"><label class="control-label">Мінімальна ціна</label><input class="form-control" name="price" placeholder="Наприклад, 100"></div>'
                f'<div class="form-group"><label class="control-label">Часовий пояс</label><select class="form-control" name="zone">{zones}</select></div>'
                '<div class="form-group"><label class="control-label">Про себе</label><textarea class="form-control" name="about">Відповідаю щодня з 9 до 23.</textarea></div>'
                '<div class="form-group"><label class="control-label">Поточний пароль</label><input type="password" class="form-control" name="password"></div>'
                '<div class="checkbox"><label><input type="checkbox" name="hide" value="1" checked> Не показувати, коли я онлайн</label></div>'
                '<div class="form-group"><button class="btn btn-primary" type="submit">Зберегти</button></div></form>')


def rules():
    rule = "Продавець зобов'язаний передати товар у строк, указаний в описі. Покупець перевіряє товар одразу після отримання й підтверджує виконання замовлення лише тоді, коли все гаразд. "
    body = "".join(f'<h3>{i}. Розділ правил</h3><p><b>{i}.1.</b> {rule * 2}</p><p class="text-muted">Штраф: до {i * 10}% суми замовлення.</p><ul><li>{rule}</li><li>Докладніше в <a href="{U}lots/210/">розділі</a>.</li></ul>' for i in range(1, 25))
    return page("Правила", head("Правила FunPay для продавців") + body, "rules")


def flood():
    say = lambda i: (f'<div class="chat-msg-item chat-msg-with-head" id="message-{i}"><div class="chat-message"><div class="media-user-name"><a class="chat-msg-author-link" href="{U}users/{42 + i % 10}/">{PEOPLE[i % 10]}</a>'
                     f' <div class="chat-msg-date" title="29 грудня, 17:{i:02d}:13">17:{i:02d}:13</div></div><div class="chat-msg-body"><div class="chat-msg-text">повідомлення номер {i}, продам і куплю</div></div></div></div>')
    return page("Секретний чат", '<div class="chat-full"><div class="chat chat-float" data-history="1" data-id="2" data-name="flood" data-tag="gg4fasam"><div class="chat-header"><div class="media-user-name h2">'
                f'<a href="{U}chat/?node=flood">Секретний чат</a></div></div><div class="chat-message-container"><div class="chat-message-list">{"".join(map(say, range(40)))}</div></div><div class="chat-form"><form action="{U}chat/message" method="post">'
                '<textarea class="form-control" name="content" placeholder="Торгівля в чаті заборонена" rows="1"></textarea><button class="btn btn-gray btn-round" type="submit"></button></form></div></div></div>', "chat-index")


def route(handler, path, q, body, state):
    """Answers with handler.reply(...) and returns True if the path is known here.

    path has no language and no slashes around it; q is the query as a dict; body is bytes.
    state is the shared dict of mock_funpay.py; add what was posted to state["posts"].
    """
    port = handler.server.server_port
    html = lambda text: handler.reply(text, kind="text/html") or True
    if handler.command == "POST":
        sent = dict(up.parse_qsl(body.decode("utf-8", "replace"), keep_blank_values=True))
        if path == "account/settings":
            state["posts"].append({"settings": sent})
            if sent.get("price") == "13":
                handler.reply({"error": True, "msg": "Перевірте дані", "errors": [["price", "Нещаслива ціна"]]})
            else:
                handler.reply({"error": False, "msg": "Налаштування збережено"})
            return True
        if path == "file/avatar":
            assert b"PNG" in body
            state["posts"].append({"avatar": len(body)})
            return handler.reply({"url": "/x.png", "fileId": 1}) or True
        if path == "orders/new":
            state["posts"].append({"buy": sent, "script": handler.headers.get("X-Requested-With") is not None})
            if sent.get("player") == "bad":
                handler.reply({"error": True, "msg": "", "errors": [["player", "Неправильне посилання"]]})
            else:
                handler.reply({"error": False, "form": f'<form action="https://pay.example.com/start?x=1&amp;y=2" method="post"><input type="hidden" name="order" value="{escape(sent.get("offer_id", ""))}"></form>'})
            return True
        return False
    pages = {"": home, "lots/210": lots, "chips/210": lots, "account/settings": lambda: settings(port), "trade/info": rules}
    if path in pages:
        return html(pages[path]())
    if path == "lots/offer":
        return html(offer(port))
    if path == "chat" and q.get("node") == "flood":
        return html(flood())
    if path.startswith("lots/") and path[5:].isdigit():
        return html(page("Порожній розділ", head("Порожній розділ") + "<p>Тут ще немає пропозицій.</p>", "lots"))
    if path == "account/notices":
        rows = "".join(f'<tr><td>{n}</td><td>{"так" if i % 2 else "ні"}</td><td>{"так" if i % 3 else "ні"}</td></tr>' for i, n in enumerate(["Нове повідомлення", "Нове замовлення", "Новини"]))
        return html(page("Сповіщення", head("Сповіщення") + f"<table class='table'><thead><tr><th>Подія</th><th>Пошта</th><th>Телеграм</th></tr></thead><tbody>{rows}</tbody></table>"))
    return False
