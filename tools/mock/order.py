"""Pretend FunPay pages for the app's order part, used by mock_funpay.py.

  SALE0001  a sale with a review that has no answer yet
  SALE0002  an open sale; `REFUSED1` is one whose refund is refused
  BUY00001  a purchase that waits for confirmation
  BUY00002  a purchase with delivered keys
Any other number is an open sale without a review.
"""
import urllib.parse as up
from html import escape

ME = 7
WHO = {42: ("Marta_K", True), 45: ("BladeRunner", False), 90: ("KeyShop", True), 91: ("steam_dealer", False)}

orders = {}


def order(uid):
    if uid not in orders:
        o = {"sale": not uid.startswith("BUY"), "state": "paid", "who": 42, "stars": 0, "text": "", "reply": "", "keys": [], "hidden": False}
        if uid == "SALE0001":
            o.update(state="closed", who=45, stars=4, text="Прийшло швидко 👍<br />\nале довелося перепитувати нік")
        elif uid == "BUY00001":
            o.update(who=90)
        elif uid == "BUY00002":
            o.update(state="closed", who=91, keys=["AAAAA-BBBBB-CCCCC", "login: maks_steam\npassword: qwerty"])
        orders[uid] = o
    return orders[uid]


def param(name, value, wide=False):
    item = f'<div class="param-item"><h5>{name}</h5><div class="text-bold">{value}</div></div>'
    return item if wide else f'<div class="col-xs-6">{item}</div>'


def review(uid, o):
    mine = "reply" if o["sale"] else "review"
    author = {"review": o["who"] if o["sale"] else ME, "reply": ME if o["sale"] else o["who"]}

    def row(name, shown, has):
        box = f'<div class="review-item-row" data-row="{name}" data-author="{author[name]}">{shown}'
        if name == mine:
            old = escape(o["reply" if name == "reply" else "text"].replace("<br />\n", "\n"))
            box += (f'<div class="review-controls"><button type="button" class="btn btn-default action" data-action="edit">Редагувати</button>'
                    f'<button type="button" class="btn btn-default action" data-action="delete">Видалити</button></div>' if has else "")
            box += (f'<div class="review-editor-{name} {"hidden" if has else ""}"><div class="review-rating-editor"></div><textarea class="form-control" rows="3">{old}</textarea>'
                    f'<button type="button" class="btn btn-primary action" data-action="save">Надіслати</button></div>')
        return box + "</div>"

    text = o["text"] or '<span class="text-muted review-empty-text">Відсутній.</span>'
    stars = f'<div class="review-item-rating"><div class="rating"><div class="rating{o["stars"]}"></div></div></div><div class="review-item-date">сьогодні о 12:30</div>' if o["stars"] else ""
    first = row("review", f'<div class="review-compiled-review">{stars}<div class="review-item-text">\n    {text}   </div></div>', bool(o["stars"]))
    answer = f'<div class="review-item-answer review-compiled-reply"><div>{o["reply"]}</div></div>' if o["reply"] else ""
    second = row("reply", answer, bool(o["reply"])) if o["stars"] and (o["sale"] or answer) else ""
    if o["state"] == "paid":
        return ""
    return f'<div class="review-container" data-order="{uid}" data-rating="{o["stars"]}" data-rating-max="5"><div class="review-item">{first}{second}</div></div>'


def page(uid):
    o = order(uid)
    name, online = WHO[o["who"]]
    status = {"paid": '<span class="text-primary">Оплачено</span>', "closed": '<span class="text-success">Закрито</span>',
              "refunded": '<span class="text-success mr20">Закрито</span> <span class="text-warning">Повернення</span>'}[o["state"]]
    tabs = "".join(f'<li class="{"active" if on else ""}"><a href="https://funpay.com/{to}">{text}</a></li>'
                   for text, to, on in [("Покупки", "orders/", not o["sale"]), ("Продажі", "orders/trade", o["sale"])])
    keys = "".join(f'<div><span class="secret-placeholder">{escape(k).replace(chr(10), "<br>")}</span></div>' for k in o["keys"])
    keys = f'<div class="param-item"><h5>Оплачені товари</h5>{keys}</div>' if keys else ""
    closed = param("Закрито", "<strong>28 грудня 2026 о 14:43 <span class=\"text-nowrap\">(годину тому)</span></strong>") if o["state"] != "paid" else ""
    deed = ""
    csrf = f'<input type="hidden" name="csrf_token" value="page-token"><input type="hidden" name="id" value="{uid}">'
    if o["sale"] and o["state"] != "refunded":
        deed = ('<button type="button" class="btn btn-default" data-toggle="modal" data-target=".modal-refund">Повернути гроші</button>'
                f'<div class="modal fade modal-refund"><div class="modal-body"><p>Ви справді хочете повернути гроші покупцеві?</p><form action="https://funpay.com/orders/refund" method="post" class="form-ajax-simple">{csrf}'
                '<button type="submit" class="btn btn-primary">Повернути</button></form></div></div>')
    elif not o["sale"] and o["state"] == "paid":
        deed = (f'<form action="https://funpay.com/orders/complete" method="post">{csrf}<button type="submit" class="btn btn-primary btn-block">Підтвердити виконання замовлення</button></form>')
    remark = '<span class="ml-3 text-bold text-warning">приховано</span>' if o["hidden"] else ""
    about = "Ключ активується в Steam у будь-якій країні.<br />\nПісля оплати напишіть, будь ласка, в чат.<br />\n<br />\nГарантія 30 днів, підтримка щодня з 9 до 23."
    return f"""<body data-app-data="{{&quot;csrf-token&quot;:&quot;csrf-token-1&quot;,&quot;userId&quot;:{ME},&quot;locale&quot;:&quot;uk&quot;}}"><header id="header"><ul class="nav navbar-nav navbar-right logged">{tabs}</ul>
<div class="user-link-name">Maksym</div></header><div id="content" class="content-orders content-orders-order">
<h1 class="page-header page-header-no-hr page-header-params">Замовлення #{uid} <br>{status}</h1>
<div class="param-list"><div class="row">{param("Гра", "Steam")}{param("Категорія", '<a href="https://funpay.com/lots/1086/">Ключі</a>')}{param("Регіон", "Без обмежень")}</div>
{param("Короткий опис", "Hollow Knight, ключ Steam, без регіональних обмежень", True)}{param("Докладний опис", about, True)}<hr>
<div class="row">{param("Кількість", "2 шт.")}{param("Посилання на обмін у Steam", "https://steamcommunity.com/tradeoffer/new/?partner=1234567&amp;token=made-up1")}</div>
<div class="row">{param("Відкрито", "<strong>28 грудня 2026 о 13:06 <span class='text-nowrap'>(2 години тому)</span></strong>")}{closed}
<div class="col-xs-6"><div class="param-item"><h5>Сума</h5><div><span class="h1 mr4 text-bold">310.50</span> <strong>₴</strong></div></div></div></div>{keys}</div>{deed}
<div class="chat chat-float" data-id="101" data-name="users-{ME}-{o["who"]}" data-user="{ME}"><div class="chat-header"><div class="media media-user {"online" if online else "offline"}">
<div class="media-left"><a href="https://funpay.com/users/{o["who"]}/"><img src="/img/layout/avatar.png" alt=""></a></div>
<div class="media-body"><div class="media-user-name"><a href="https://funpay.com/users/{o["who"]}/">{name}</a></div><div class="media-user-status">{"Онлайн" if online else "Був 3 години тому"}</div></div></div>
<div class="dropdown"><ul class="dropdown-menu"><li><a href="https://support.funpay.com/tickets/new" target="_blank">Поскаржитись</a></li>
<li><a href="javascript:void(0)" class="form-ajax-simple" data-action="https://funpay.com/chat/mute" data-fields="{{&quot;node_id&quot;:41854533,&quot;mute&quot;:1}}">Заблокувати</a></li></ul></div></div>
<div class="chat-form"><form action="https://funpay.com/chat/message" method="post"><textarea name="content"></textarea><button type="submit"></button></form></div></div>
<div class="review-list"><div class="order-review"><h5 class="mb10"><span>Відгук</span>{remark}</h5>{review(uid, o)}</div></div></div></body>"""


def route(handler, path, q, body, state):
    """Answers with handler.reply(...) and returns True if the path is known here.

    path has no language and no slashes around it; q is the query as a dict; body is bytes.
    state is the shared dict of mock_funpay.py; add what was posted to state["posts"].
    """
    if handler.command == "GET" and path.startswith("orders/") and path.count("/") == 1:
        uid = path[7:]
        if len(uid) != 8:
            return False
        handler.reply(page(uid), kind="text/html")
        return True
    if handler.command != "POST" or path not in ("orders/refund", "orders/complete", "orders/review", "orders/reviewDelete", "chat/mute"):
        return False
    form = {k: v[0] for k, v in up.parse_qs(body.decode(), keep_blank_values=True).items()}
    assert form.pop("csrf_token") == "csrf-token-1", "the session's own token"
    state["posts"].append({path: form})
    if path == "chat/mute":
        handler.reply({"error": False, "msg": "Користувача заблоковано."})
        return True
    uid = form.get("orderId") or form["id"]
    o = order(uid)
    if path == "orders/refund":
        if uid == "REFUSED1":
            handler.reply({"error": True, "msg": "Замовлення вже закрито адміністратором."})
            return True
        o["state"] = "refunded"
        handler.reply({"error": False, "msg": ""})
    elif path == "orders/complete":
        # A plain form: the browser is sent back to the order.
        o["state"] = "closed"
        handler.reply("", 302, headers=[("Location", f"/uk/orders/{uid}/")])
    else:
        assert form["authorId"] == str(ME)
        if "матюк" in form.get("text", ""):
            handler.reply({"error": True, "msg": "Текст містить заборонені слова."}, 400)
            return True
        gone = path.endswith("Delete")
        text = "" if gone else escape(form["text"]).replace("\n", "<br />\n")
        if o["sale"]:
            assert gone or form["rating"] == ""
            o["reply"] = text
        else:
            o["text"], o["stars"] = text, 0 if gone else int(form["rating"])
        handler.reply({"error": False, "content": review(uid, o)})
    return True
