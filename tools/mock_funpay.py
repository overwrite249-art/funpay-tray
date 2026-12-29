"""A pretend FunPay for testing the app without an account.

    python tools/mock_funpay.py 8099
    FUNPAY_TRAY_BASE=http://127.0.0.1:8099 cargo run

Sign in with the key `testkey1234`. The app honours FUNPAY_TRAY_BASE only in
debug builds and with `--features mock`. Extra paths for scripts:
  /mock/incoming?chat=101&text=hi   a buyer writes
  /mock/fail?mode=429|403|500|off   break every request
  /mock/stranger?name=New&text=hi   someone writes for the first time
  /mock/order?buyer=42&id=NEW00001  a buyer pays for an order
  /mock/confirm?id=NEW00001         the buyer confirms it
  /mock/review?id=NEW00001&stars=5&text=ok   the buyer leaves a review
  /mock/picture?chat=101&w=1600&h=1000   a buyer sends a picture
  /mock/update?version=9.9.9&file=x.exe   a new release of the app; it asks for
                                    these at FUNPAY_TRAY_UPDATES=http://127.0.0.1:8099/updates
  /mock/log                         what the app asked for
"""
import hashlib
import http.server
import json
import sys
import threading
import time
import struct
import urllib.parse as up
import zlib
from html import escape

from mock import offers, order, site

ME, KEY, CSRF = 7, "testkey1234", "csrf-token-1"
lock = threading.Lock()
state = {"mode": "off", "log": [], "msg": 1000, "raised": {}, "posts": [], "orders": [], "orders_tag": 1, "release": None, "reviewed": [], "reviews": []}

PEOPLE = {
    101: (42, "Marta_K", ["Привіт! Золото ще є в наявності?", "Так, до 50 000. Скільки потрібно?", "20 000, сервер Kazzak",
                          "Покупатель Marta_K оплатил заказ #QX7R2M4P. Marta_K, не забудьте потом нажать кнопку «Подтвердить выполнение заказа».",
                          "Чекаю на пошті, нік Lunaria", "Готово, відправив! Перевір, будь ласка"]),
    102: (43, "nightfox", ["is the steam key region free?", "Yes, it works everywhere", "ok thx, will buy tonight"]),
    103: (44, "Oleksandr77", ["Доброго дня", "Є знижка, якщо взяти 3 штуки? Дивіться https://funpay.com/lots/offer?id=555"]),
    104: (45, "BladeRunner", ["Everything arrived, great seller"]),
    105: (46, "Іванка", ["Дякую!"]),
    106: (47, "gg_wp_2009", ["а можно быстрее"]),
    107: (48, "Tetiana.S", ["Підкажіть, коли будете онлайн?"]),
    108: (49, "xX_Trader_Xx", [f"message number {i}" for i in range(1, 31)] + ["Hello, do you have more accounts?"]),
}
chats = {}
for cid, (uid, name, texts) in PEOPLE.items():
    log = []
    for i, text in enumerate(texts):
        state["msg"] += 1
        sys_msg = "оплатил заказ" in text
        log.append({"id": state["msg"], "author": 0 if sys_msg else (uid if i % 2 == 0 else ME), "text": text, "at": f"17:{(10 + i) % 60:02d}:05"})
    chats[cid] = {"uid": uid, "name": name, "log": log, "read": log[-1]["id"]}
chats[103]["read"] = chats[107]["read"] = 0


def node(cid):
    return f"users-{ME}-{chats[cid]['uid']}"


def msg_html(m, head):
    if m["author"] == 0:
        return f'<div class="chat-msg-item"><div class="chat-message"><div class="alert alert-info" role="alert">{escape(m["text"])}</div></div></div>'
    name = "Maksym" if m["author"] == ME else next(c["name"] for c in chats.values() if c["uid"] == m["author"])
    top = f'<div class="media-user-name"><a href="https://funpay.com/users/{m["author"]}/" class="chat-msg-author-link">{name}</a> <div class="chat-msg-date" title="25 грудня, {m["at"]}">{m["at"]}</div></div>' if head else ""
    if m.get("image"):
        return top + f'<div class="chat-msg-body"><a class="chat-img-link" href="{m["image"]}"><img class="chat-img" src="{m["image"]}" alt="a.png"></a></div>'
    return top + f'<div class="chat-msg-body"><div class="chat-msg-text">{escape(m["text"]).replace(chr(10), "<br>")}</div></div>'


def bookmarks():
    out = []
    for cid, c in sorted(chats.items(), key=lambda kv: -kv[1]["log"][-1]["id"]):
        last = c["log"][-1]
        unread = "unread" if last["author"] != ME and last["id"] > c["read"] else ""
        text = "Зображення" if last.get("image") else last["text"]
        out.append(f'<a href="https://funpay.com/chat/?node={cid}" class="contact-item {unread}" data-id="{cid}" data-name="{node(cid)}" data-node-msg="{last["id"]}" data-user-msg="{c["read"]}">'
                   f'<div class="contact-item-photo"><div class="avatar-photo" style="background-image: url(/img/layout/avatar.png);"></div></div>'
                   f'<div class="media-user-name">{escape(c["name"])}</div><div class="contact-item-message">{escape(text)}</div><div class="contact-item-time">{last["at"][:5]}</div></a>')
    return "".join(out)


def add(cid, author, text, image=None):
    state["msg"] += 1
    m = {"id": state["msg"], "author": author, "text": text, "at": time.strftime("%H:%M:%S")}
    if image:
        m["image"] = image
    chats[cid]["log"].append(m)
    return m


def picture(w, h):
    """A PNG with a frame and a grid, so scaling and moving are easy to see."""
    rows = []
    for y in range(h):
        row = bytearray(b"\0")
        for x in range(w):
            edge = min(x, y, w - 1 - x, h - 1 - y) < 12
            row += b"\xe0\x40\x30" if edge else b"\xff\xff\xff" if x % 100 < 3 or y % 100 < 3 else bytes((40, 60 + 120 * x // w, 90 + 120 * y // h))
        rows.append(bytes(row))
    part = lambda kind, data: struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    return b"\x89PNG\r\n\x1a\n" + part(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + part(b"IDAT", zlib.compress(b"".join(rows))) + part(b"IEND", b"")


def orders_page():
    # Different regulars, so every buyer color shows up.
    who = [(42, "Marta_K")] * 12 + [(43, "nightfox")] * 6 + [(45, "BladeRunner")] * 3 + [(46, "Іванка")] + [(60 + i, n) for i, n in enumerate(["pesto", "Zaika", "R1dge", "Mykola_88", "lunapark"])]
    who = who + [(70 + i, f"player{i}") for i in range(42 - len(who))]
    who = [who[i * 17 % 42] for i in range(42)]
    goods = [("20 000 золота, Kazzak, EU", "World of Warcraft, Золото"), ("Steam key, Hollow Knight, region free", "Steam, Ключі"),
             ("Прокачка персонажа 60-70", "World of Warcraft, Послуги"), ("Discord Nitro, 1 month", "Discord, Nitro")]
    rows = []
    names = {uid: name for uid, name, _ in PEOPLE.values()}
    for o in reversed(state["orders"]):
        rows.append(f'<a href="https://funpay.com/orders/{o["id"]}/" class="tc-item {"info" if o["open"] else ""}"><div class="tc-date"><div class="tc-date-time">сьогодні, 21:00</div></div>'
                    f'<div class="tc-order">#{o["id"]}</div><div class="order-desc"><div>Discord Nitro, 1 month</div><div class="text-muted">Discord, Nitro</div></div>'
                    f'<div class="tc-user"><div class="media-user-name"><span data-href="https://funpay.com/users/{o["buyer"]}/">{names[o["buyer"]]}</span></div></div>'
                    f'<div class="tc-price">310.00 <span class="unit">₴</span></div></a>')
    for i in range(42):
        day = i // 3
        when = ["сьогодні", "вчора"][day] if day < 2 else f"{25 - day} грудня"
        cls = "info" if i in (0, 2) else "warning" if i in (9, 20) else ""
        g, s = goods[i % 4]
        price = [420, 89.5, 1250, 310][i % 4] * (1 + (i * 7 % 5) / 4)
        cur = "₴" if i % 7 else "$"
        price = price if i % 7 else 12.5
        rows.append(f'<a href="https://funpay.com/orders/ORD{i:05d}/" class="tc-item {cls}"><div class="tc-date"><div class="tc-date-time">{when}, {20 - i % 12}:{i:02d}</div></div>'
                    f'<div class="tc-order">#ORD{i:05d}</div><div class="order-desc"><div>{g}</div><div class="text-muted">{s}</div></div>'
                    f'<div class="tc-user"><div class="media-user-name"><span data-href="https://funpay.com/users/{who[i][0]}/">{who[i][1]}</span></div></div>'
                    f'<div class="tc-price">{price:.2f} <span class="unit">{cur}</span></div></a>')
    return ('<body data-app-data="{}"><div class="user-link-name">Maksym</div>' + "".join(rows) +
            '<input type="hidden" name="continue" value="NEXT0001"></body>')


def reviews_page(want, start):
    # New ones first, then forty old ones.
    names = [(42, "Marta_K"), (45, "BladeRunner"), (46, "Іванка"), (43, "nightfox"), (71, "player1")]
    texts = ["Все супер, швидко і без проблем!", "Быстро и без траблов. 🍉", "ok", "", "Дуже задоволений: продавець відповів за хвилину, пояснив, як активувати ключ, і дочекався, поки все запрацює.<br>Буду брати ще.",
             "Чекав дві години, але золото прийшло повністю"]
    old = [{"id": f"REV{i:05d}", "who": names[i % 5], "stars": [5, 5, 5, 4, 5, 3, 5, 1][i % 8], "text": texts[i % 6],
            "at": f"{28 - i % 28} листопада 2026 о 1{i % 10}:{i:02d}, місяць тому", "reply": "Дякую! Звертайтесь ще." if i % 3 == 0 else ""} for i in range(40)]
    every = [r for r in state["reviews"][::-1] + old if not want or r["stars"] == int(want)]
    rows = []
    for r in every[start:start + 25]:
        star = f'<div class="rating"><div class="rating{r["stars"]}"></div></div>'
        uid, name = r["who"]
        reply = f'<div class="review-item-row"><div class="h5 mb5">Відповідь продавця</div><div class="review-item-answer review-compiled-reply"><div>{r["reply"]}</div></div></div>' if r["reply"] else ""
        rows.append(f'<div class="review-container"><div class="review-item"><div class="review-item-row"><div class="review-compiled-review"><div class="review-item-user">'
                    f'<div class="review-item-photo"><a href="https://funpay.com/users/{uid}/"><img src="/img/layout/avatar.png" alt="" /></a></div><div class="review-item-rating pull-right hidden-xs">{star}</div>'
                    f'<div class="media-user-name"><a href="https://funpay.com/users/{uid}/">{escape(name)}</a></div><div class="review-item-order"><a href="https://funpay.com/orders/{r["id"]}/">Замовлення\n #{r["id"]}</a></div>'
                    f'<div class="review-item-date">{r["at"]}</div><div class="review-item-detail">Discord, 310 ₴</div></div><div class="review-item-text">\n   {r["text"]} </div></div></div>{reply}</div></div>')
    more = str(start + 25) if start + 25 < len(every) else ""
    return ('<div class="dyn-table"><div class="dyn-table-body">' + "".join(rows) + f'</div></div><form method="post" class="dyn-table-form" action="https://funpay.com/users/reviews">'
            f'<input type="hidden" name="user_id" value="{ME}"><input type="hidden" name="continue" value="{more}"><input type="hidden" name="filter" value="{want}"></form>')


def rating():
    shares = "".join(f'<div class="rating-full-item{n}"><div class="rating-mini"></div><div class="rating-progress"><div style="width: {w}%;"></div></div></div>' for n, w in zip((5, 4, 3, 2, 1), (74, 13, 8, 0, 5)))
    return ('<div class="rating-value text-nowrap"><span class="big">4.8</span> <span class="inline-block-vat">з 5</span></div><div class="rating-full">' + shares +
            f'</div><div class="rating-full-count"><a href="#reviews">Всього {1240 + len(state["reviews"])}<br>відгуків</a></div>')


class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *a):
        pass

    def reply(self, body, code=200, kind="application/json", headers=()):
        data = body if isinstance(body, bytes) else (json.dumps(body) if not isinstance(body, str) else body).encode()
        self.send_response(code)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(data)))
        for k, v in headers:
            self.send_header(k, v)
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        self.handle_any(b"")

    def do_POST(self):
        self.handle_any(self.rfile.read(int(self.headers.get("Content-Length", 0))))

    def handle_any(self, body):
        url = up.urlparse(self.path)
        q = dict(up.parse_qsl(url.query))
        path = url.path.replace("/uk/", "/", 1).strip("/")
        with lock:
            if path.startswith("mock/"):
                return self.mock(path[5:], q)
            if path.startswith("updates/"):
                return self.updates(path[8:])
            if path.startswith("pic/"):
                assert "Cookie" not in self.headers, "the key must not go to the picture host"
                state["log"].append(f"GET {path}")
                return self.reply(picture(*map(int, path[4:-4].split("x")[:2])), kind="image/png")
            state["log"].append(f"{self.command} {path}")
            if state["mode"] != "off":
                return self.reply("busy", int(state["mode"]), "text/plain")
            cookies = dict(p.strip().split("=", 1) for p in self.headers.get("Cookie", "").split(";") if "=" in p)
            if cookies.get("golden_key") != KEY:
                return self.reply("", 302, headers=[("Location", "/account/login")])
            assert self.headers.get("FunPay-Client", "").startswith("FunPayTray/"), "client header"
            self.route(path, q, body, cookies)

    def mock(self, what, q):
        if what == "incoming":
            add(int(q["chat"]), chats[int(q["chat"])]["uid"], q["text"])
        elif what == "fail":
            state["mode"] = q["mode"]
        elif what == "stranger":
            cid, uid = 200 + len(chats), 300 + len(chats)
            chats[cid] = {"uid": uid, "name": q["name"], "log": [], "read": 0}
            add(cid, uid, q["text"])
        elif what == "order":
            state["orders"].append({"id": q["id"], "buyer": int(q["buyer"]), "open": True})
            state["orders_tag"] += 1
        elif what == "confirm":
            next(o for o in state["orders"] if o["id"] == q["id"])["open"] = False
            state["orders_tag"] += 1
        elif what == "review":
            state["reviewed"].append(q["id"])
            buyer = next((o["buyer"] for o in state["orders"] if o["id"] == q["id"]), int(q.get("buyer", 45)))
            cid = next(i for i, c in chats.items() if c["uid"] == buyer)
            state["reviews"].append({"id": q["id"], "who": (buyer, chats[cid]["name"]), "stars": int(q.get("stars", 5)), "text": escape(q.get("text", "ok")),
                                     "at": time.strftime("сьогодні о %H:%M"), "reply": ""})
            add(cid, 0, f"Покупець {chats[cid]['name']} залишив відгук до замовлення #{q['id']}.")
        elif what == "picture":
            cid = int(q["chat"])
            add(cid, chats[cid]["uid"], "", f"http://127.0.0.1:{self.server.server_port}/pic/{q.get('w', 1600)}x{q.get('h', 1000)}.png")
        elif what == "update":
            state["release"] = (q["version"], open(q["file"], "rb").read())
        elif what == "log":
            log, state["log"] = state["log"], []
            return self.reply({"log": log, "posts": state["posts"]})
        self.reply({"ok": True})

    def updates(self, what):
        assert "Cookie" not in self.headers, "the key must not leave funpay.com"
        version, data = state["release"] or ("0.0.1", b"old")
        if what == "latest":
            return self.reply("", 302, headers=[("Location", f"http://127.0.0.1:{self.server.server_port}/updates/tag/v{version}")])
        assert what.startswith(f"download/v{version}/funpay-tray.exe"), what
        if what.endswith(".sha256"):
            return self.reply(f"{hashlib.sha256(data).hexdigest()} *funpay-tray.exe\n", kind="application/octet-stream")
        state["log"].append("GET update file")
        self.reply(data, kind="application/octet-stream")

    def route(self, path, q, body, cookies):
        if path == "" and "setlocale" in q:
            state["posts"].append({"setlocale": q["setlocale"]})
            return self.reply("<body></body>", kind="text/html")
        if path == "api/account/get":
            return self.reply({"status": "SUCCESS", "data": {"user_id": ME, "username": "Maksym", "locale": "ru", "currency": "UAH", "banned": False,
                                                              "session": {"csrf_token": CSRF}, "balances": {"RUB": {"amount": "1250.5"}, "USD": {"amount": 34}, "EUR": {"amount": 0}}}},
                              headers=[("Set-Cookie", "PHPSESSID=sess1; path=/; HttpOnly")])
        if path == "api/orders/get":
            ask = json.loads(body)
            assert self.headers["Content-Type"] == "application/json" and ask["include"] == ["review"]
            state["posts"].append({"reviews of": ask["order_uids"]})
            return self.reply({"status": "SUCCESS", "data": {i: {"order_uid": i, "review": {
                "text": "ok" if i in state["reviewed"] else None, "rating": 5 if i in state["reviewed"] else None, "reply": None, "hidden": False}} for i in ask["order_uids"]}})
        if path == "api/catalog/get":
            return self.reply({"status": "SUCCESS", "data": {"games": [
                {"game_id": 1, "name": "World of Warcraft", "sections": [{"type_id": "lot", "local_id": 210, "name": "Послуги"}, {"type_id": "lot", "local_id": 211, "name": "Предмети"}, {"type_id": "chip", "local_id": 2, "name": "Золото"}]},
                {"game_id": 2, "name": "Steam", "sections": [{"type_id": "lot", "local_id": 1086, "name": "Ключі"}]}]}})
        if path == f"users/{ME}":
            return self.reply(f'<body><div class="user-link-name">Maksym</div>{rating()}{offers.profile()}{reviews_page("", 0)}</body>', kind="text/html")
        if path == "users/reviews":
            form = {k: v[0] for k, v in up.parse_qs(body.decode(), keep_blank_values=True).items()}
            assert form["user_id"] == str(ME) and self.headers.get("X-Requested-With") == "XMLHttpRequest"
            state["posts"].append({"reviews with stars": form["filter"], "from": form["continue"]})
            return self.reply(reviews_page(form["filter"], int(form["continue"] or 0)), kind="text/html")
        if path in ("orders/trade", "orders"):
            if self.command == "POST":
                return self.reply('<a class="tc-item"><div class="tc-date-time">3 грудня, 9:00</div><div class="tc-order">#OLD00001</div><div class="order-desc"><div>Old order</div></div><div class="tc-price">55 ₴</div></a>', kind="text/html")
            return self.reply(orders_page(), kind="text/html")
        if path in ("account/balance", "users/transactions"):
            return self.finances(q, up.parse_qs(body.decode()))
        if path in ("withdraw/calc", "withdraw/withdraw"):
            form = {k: v[0] for k, v in up.parse_qs(body.decode(), keep_blank_values=True).items()}
            assert form["csrf_token"] == CSRF
            state["posts"].append({path: form})
            whole = float(form.get("amount_int") or float(form["amount_ext"]) / 0.45)
            if path == "withdraw/calc":
                return self.reply({"amount_int": f"{whole:.2f}", "amount_ext": f"{whole * 0.45:.2f}"})
            if whole > 1000:
                return self.reply({"error": True, "msg": "Недостатньо коштів на балансі."})
            if form["preview"]:
                return self.reply({"error": False, "wallet": form["wallet"], "amount_int": f"{whole:.2f} ₽", "amount_ext": f"{whole * 0.45:.2f} ₴", "twofactor_enabled": True})
            if form["twofactor_code"] != "123456":
                return self.reply({"twofactor_error": True, "twofactor_msg": "Невірний код."})
            return self.reply({"url": "https://funpay.com/uk/account/balance"})
        if path == "lots/raise":
            form = up.parse_qs(body.decode())
            game = form["game_id"][0]
            state["posts"].append({"raise": game, "nodes": form["node_ids[]"]})
            if time.time() - state["raised"].get(game, 0) < 14400:
                return self.reply({"error": True, "msg": "Зачекайте 4 години."})
            state["raised"][game] = time.time()
            return self.reply({"error": False, "msg": "Пропозиції піднято."})
        if path == "file/addChatImage":
            assert b'name="file"' in body and b"PNG" in body
            return self.reply({"fileId": 777, "fileName": "a.png"})
        if path == "chat/history":
            cid = next(c for c in chats if node(c) == q["node"])
            old = [{"id": i, "author": chats[cid]["uid"], "text": f"earlier message {i}", "at": "09:00:00"} for i in range(900, 930)] if int(q["last_message"]) > 930 else []
            return self.reply({"chat": {"node": {"id": cid, "name": node(cid)}, "messages": [{"id": m["id"], "author": m["author"], "html": msg_html(m, True)} for m in old]}})
        if path == "runner":
            return self.runner(up.parse_qs(body.decode(), keep_blank_values=True), cookies)
        if not any(part.route(self, path, q, body, state) for part in (order, offers, site)):
            self.reply("?", 404, "text/plain")

    def finances(self, q, form):
        kinds = {"order": 0, "withdraw": 1, "payment": 2}
        want = q.get("filter") or form.get("filter", [""])[0]
        rows = []
        for i in range(24):
            kind = 1 if i in (4, 15) else 2 if i == 9 else 0
            if want and kinds.get(want, 3) != kind:
                continue
            title = [f"Замовлення #ORD{i:05d}", f"Виведення коштів #88{i:05d}", f"Поповнення балансу #24{i:05d}"][kind]
            note = '<span class="tc-payment-number">•• 1232</span>' if kind else ""
            state, word = ("cancel", "Скасовано") if i == 15 else ("waiting", "Очікування") if i in (0, 4) else ("complete", "Завершено")
            amount = f"&minus; {900 + i}.00" if kind == 1 else f"+ {120 + i * 37}.50"
            rows.append(f'<div class="tc-item transaction-status-{state}" data-transaction="{7000 - i}"><div class="tc-date"><span class="tc-date-time">{25 - i} грудня, 14:{i:02d} </span></div>'
                        f'<div class="tc-desc"><span class="tc-title">{title}</span>{note}</div><div class="tc-status transaction-status">{word}</div><div class="tc-price">{amount} <span class="unit">₽</span></div></div>')
        box = {"currencies": {"rub": {"name": "Рублі", "unit": "₽", "channels": [{"extCurrency": "card_uah", "name": "Картка (UAH)", "feeInfo": "Комісія 3 %, мінімум 200 ₽", "selected": True}, {"extCurrency": "usdt", "name": "USDT TRC20", "feeInfo": "Комісія 5 %"}]},
                              "usd": {"name": "Долари", "unit": "$", "channels": [{"extCurrency": "usdt", "name": "USDT TRC20", "feeInfo": ""}]}},
               "extCurrencies": {"card_uah": {"name": "Гривні", "unit": "₴", "walletName": "Номер картки", "wallets": ["4444 •••• 1232"]}, "usdt": {"name": "USDT", "unit": "USDT", "walletName": "Адреса гаманця", "wallets": []}}}
        withdraw = (f'<div class="modal hidden"><div class="withdraw-box" data-data="{escape(json.dumps(box))}"><form action="https://funpay.com/uk/withdraw/withdraw"><input type="hidden" name="csrf_token" value="old">'
                    '<input type="hidden" name="preview" value="1"></form></div></div>')
        head = withdraw + '<div class="user-link-name">Maksym</div><span class="balances-value">1 250.50 ₽</span><span class="balances-value">1 000 ₽</span><span class="balances-value">34 $</span>'
        more = "" if self.command == "POST" else '<input type="hidden" name="continue" value="26924320">'
        self.reply(f"<body>{head}{''.join(rows[:6] if self.command == 'POST' else rows)}{more}</body>", kind="text/html")

    def runner(self, form, cookies):
        assert form["csrf_token"] == [CSRF] and cookies.get("PHPSESSID") == "sess1", "session"
        assert self.headers.get("X-Requested-With") == "XMLHttpRequest"
        objects, req = json.loads(form["objects"][0]), json.loads(form["request"][0])
        out, response = [], False
        if req:
            d = req["data"]
            cid = next((c for c in chats if node(c) == d["node"]), None)
            if cid is None:
                # The first message to somebody new starts a conversation.
                uid = int(d["node"].rsplit("-", 1)[1])
                cid = 900 + uid
                chats[cid] = {"uid": uid, "name": "NewSeller", "log": [], "read": 0}
            if d["content"] == "fail":
                response = {"error": "Не можна надсилати повідомлення занадто часто."}
            else:
                add(cid, ME, d["content"], "https://sfunpay.com/s/chat/none.png" if d.get("image_id") else None)
                state["posts"].append({"send": d["content"], "chat": cid, "image": d.get("image_id")})
                response = {"error": None}
        for o in objects:
            if o["type"] == "chat_bookmarks":
                tag = f"b{state['msg']}-{sum(c['read'] for c in chats.values())}"
                if o["tag"] != tag:
                    out.append({"type": o["type"], "id": ME, "tag": tag, "data": {"counter": 1, "html": bookmarks()}})
            elif o["type"] == "orders_counters" and o["tag"] != f"o{state['orders_tag']}":
                out.append({"type": o["type"], "id": ME, "tag": f"o{state['orders_tag']}", "data": {"buyer": 0, "seller": 2}})
            elif o["type"] == "c-p-u" and o["tag"] != "v1":
                out.append({"type": o["type"], "id": o["id"], "tag": "v1", "data": {"html": {"desktop": '<a href="https://funpay.com/lots/offer?id=555">Золото, Kazzak (EU)</a>'}}})
            elif o["type"] == "chat_node" and not any(node(c) == o["id"] for c in chats):
                out.append({"type": "chat_node", "id": o["id"], "tag": "", "data": False})
            elif o["type"] == "chat_node":
                cid = next(c for c in chats if node(c) == o["id"])
                log = chats[cid]["log"]
                chats[cid]["read"] = log[-1]["id"]
                new = [m for m in log if m["id"] > o["data"]["last_message"]]
                if new or not o["tag"]:
                    prev, items = None, []
                    for m in new:
                        items.append({"id": m["id"], "author": m["author"], "html": msg_html(m, m["author"] != prev)})
                        prev = m["author"]
                    out.append({"type": "chat_node", "id": o["id"], "tag": f"n{log[-1]['id']}", "data": {"node": {"id": cid, "name": node(cid), "silent": False}, "messages": items}})
        self.reply({"objects": out, "response": response})


if __name__ == "__main__":
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 8099
    http.server.ThreadingHTTPServer(("127.0.0.1", port), Handler).serve_forever()
