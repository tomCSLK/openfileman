//! Anmelden an Servern (Schritt 4b.3): eigener Dialog statt des GTK-Standarddialogs.
//!
//! gvfs fragt über eine `gio::MountOperation` nach Benutzer und Passwort („ask-password“). Was der Dialog
//! zeigt, richtet sich nach dem, was der Server braucht (Flags): Domäne nur, wenn verlangt (SMB), „Als Gast“
//! nur, wenn möglich, „Passwort merken“ nur, wenn der Schlüsselbund es kann. Nach „Verbinden“ bleibt der
//! Dialog offen, bis das Einbinden fertig ist; fragt der Server erneut, war die Anmeldung falsch: Meldung im
//! Dialog, Eingaben bleiben stehen. Rückfragen des Servers („ask-question“, z. B. ein unbekannter
//! SSH-Schlüssel) kommen als eigene Rückfrage mit den Antworten des Servers.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use dm_i18n::tr;
use gtk::{gio, glib};

/// Wohin angemeldet wird (Kopf des Dialogs).
#[derive(Clone, Default)]
pub struct Header {
    pub name: String,
    pub detail: String,
}

impl Header {
    /// Aus einer Netzadresse: Name (gemerkter Name oder Rechner), darunter Freigabe, Art und Adresse.
    pub fn of(file: &gio::File, name: Option<&str>) -> Self {
        let uri = file.uri().to_string();
        let target = dm_core::net::target_of(&uri);
        let scheme = file.uri_scheme().map(|s| s.to_string()).unwrap_or_default();
        let host = target.as_ref().map(|t| t.host.clone()).unwrap_or_else(|| uri.clone());
        let mut parts = Vec::new();
        if scheme == "smb"
            && let Some(share) = glib::Uri::parse(&uri, glib::UriFlags::NONE)
                .ok()
                .and_then(|u| u.path().split('/').find(|s| !s.is_empty()).map(|s| glib::Uri::unescape_string(s, None::<&str>).map(|s| s.to_string()).unwrap_or(s.to_string())))
        {
            parts.push(tr!("login-share", name = share));
        }
        parts.push(scheme_name(&scheme));
        parts.push(uri.clone());
        Header { name: name.map(str::to_string).unwrap_or(host), detail: parts.join(" · ") }
    }
}

fn scheme_name(scheme: &str) -> String {
    match scheme {
        "dav" => "WebDAV".into(),
        "davs" => "WebDAV (TLS)".into(),
        s => s.to_uppercase(),
    }
}

/// Zustand einer Anmeldung: der offene Dialog, die Rückfrage, die auf Antwort wartet, und die Versuche.
struct State {
    parent: Option<gtk::Widget>,
    header: Header,
    form: RefCell<Option<Form>>,
    /// Rückfrage von gvfs, die auf „Verbinden“ wartet
    pending: RefCell<Option<gio::MountOperation>>,
    /// Nach abgelehnter Anmeldung erneut „Verbinden“: die nächste Rückfrage gleich mit dem Formular beantworten
    resubmit: Cell<bool>,
    /// Wartet auf „Verbinden“ (true) bzw. Schließen (false) nach abgelehnter Anmeldung
    retry: RefCell<Option<async_channel::Sender<bool>>>,
    asked: Cell<u32>,
    /// Vom Benutzer geschlossen (Abbrechen, Esc): danach keine Fehlermeldung
    cancelled: Cell<bool>,
    /// Prüfhilfe DM_ANMELDEN: Antworten der Reihe nach
    answers: RefCell<Vec<String>>,
}

/// Die Bedienelemente des Dialogs.
#[derive(Clone)]
struct Form {
    dialog: adw::Dialog,
    go: gtk::Button,
    guest: Option<gtk::ToggleButton>,
    user: adw::EntryRow,
    domain: adw::EntryRow,
    password: adw::PasswordEntryRow,
    remember: adw::ComboRow,
    error: gtk::Box,
    fields: gtk::Box,
    /// „Verbinden“ ist gedrückt, gvfs arbeitet
    busy: Rc<Cell<bool>>,
}

impl State {
    fn new(parent: Option<gtk::Widget>, header: Header) -> Rc<Self> {
        let answers = crate::fileops::test_env("DM_ANMELDEN")
            .map(|v| v.split(';').map(str::to_string).collect())
            .unwrap_or_default();
        Rc::new(State {
            parent,
            header,
            form: RefCell::new(None),
            pending: RefCell::new(None),
            resubmit: Cell::new(false),
            retry: RefCell::new(None),
            asked: Cell::new(0),
            cancelled: Cell::new(false),
            answers: RefCell::new(answers),
        })
    }

    fn form(&self) -> Option<Form> {
        self.form.borrow().clone()
    }

    /// Einbinden versuchen, bis es klappt oder der Dialog geschlossen wird. Lehnt der Server die Anmeldung
    /// ab, ohne neu zu fragen (z. B. WebDAV), bleibt der Dialog mit der Meldung offen.
    async fn run<Fut>(self: &Rc<Self>, mount: impl Fn(gio::MountOperation) -> Fut) -> Result<(), glib::Error>
    where
        Fut: std::future::Future<Output = Result<(), glib::Error>>,
    {
        loop {
            let r = mount(operation(self)).await;
            let Err(e) = &r else { break self.finish(r) };
            if self.cancelled.get() {
                break self.finish(Err(glib::Error::new(gio::IOErrorEnum::FailedHandled, "abgebrochen")));
            }
            let Some(form) = self.form().filter(|_| rejected(e)) else { break self.finish(r) };
            let (tx, rx) = async_channel::bounded(1);
            self.retry.replace(Some(tx));
            show_rejected(&form);
            test_answer(self, &form);
            if rx.recv().await != Ok(true) {
                break self.finish(Err(glib::Error::new(gio::IOErrorEnum::FailedHandled, "abgebrochen")));
            }
        }
    }

    fn finish(&self, r: Result<(), glib::Error>) -> Result<(), glib::Error> {
        // erst herausnehmen: das Schließen meldet sich über `closed` zurück
        let form = self.form.take();
        if let Some(f) = form {
            f.dialog.force_close();
        }
        r
    }

    /// „Verbinden“: wartende Rückfrage beantworten bzw. neuen Versuch starten.
    fn submit(&self) {
        let Some(f) = self.form() else { return };
        if f.busy.get() {
            return;
        }
        f.busy.set(true);
        set_busy(&f, true);
        f.error.set_visible(false);
        f.password.remove_css_class("error");
        if let Some(op) = self.pending.take() {
            answer(&f, &op);
        } else if let Some(tx) = self.retry.take() {
            self.resubmit.set(true);
            let _ = tx.send_blocking(true);
        }
    }

    /// Dialog zu (Abbrechen, Esc): gvfs bekommt „abgebrochen“ bzw. der nächste Versuch entfällt.
    fn closed(&self) {
        // Nicht über `finish` geschlossen: der Benutzer hat abgebrochen
        if self.form.replace(None).is_some() {
            self.cancelled.set(true);
        }
        if let Some(op) = self.pending.take() {
            op.reply(gio::MountOperationResult::Aborted);
        }
        if let Some(tx) = self.retry.take() {
            let _ = tx.send_blocking(false);
        }
    }
}

/// Bindet den Ort ein (fragt bei Bedarf mit dem eigenen Dialog nach). Der Dialog schließt danach.
pub async fn mount_location(file: &gio::File, parent: Option<gtk::Widget>, header: Header) -> Result<(), glib::Error> {
    let st = State::new(parent, header);
    st.run(|op| file.mount_enclosing_volume_future(gio::MountMountFlags::NONE, Some(&op))).await
}

/// Bindet einen Datenträger bzw. ein Online-Konto ein.
pub async fn mount_volume(v: &gio::Volume, parent: Option<gtk::Widget>) -> Result<(), glib::Error> {
    let header = Header {
        name: v.name().to_string(),
        detail: v.activation_root().map(|r| r.uri().to_string()).unwrap_or_default(),
    };
    let st = State::new(parent, header);
    st.run(|op| v.mount_future(gio::MountMountFlags::NONE, Some(&op))).await
}

/// Abbruch durch den Benutzer bzw. schon erledigt: keine Fehlermeldung nötig.
pub fn quiet(e: &glib::Error) -> bool {
    e.matches(gio::IOErrorEnum::FailedHandled) || e.matches(gio::IOErrorEnum::Cancelled)
}

/// Hat der Server die Anmeldung abgelehnt? (gvfs meldet das je nach Art verschieden)
fn rejected(e: &glib::Error) -> bool {
    if e.matches(gio::IOErrorEnum::PermissionDenied) {
        return true;
    }
    let m = e.message().to_lowercase();
    ["unauthorized", "401", "authentication", "anmeldung", "permission denied", "zugriff verweigert", "passwor"]
        .iter()
        .any(|k| m.contains(k))
}

fn show_rejected(f: &Form) {
    f.busy.set(false);
    set_busy(f, false);
    f.error.set_visible(true);
    f.password.add_css_class("error");
    f.password.grab_focus();
}

/// Eingaben an gvfs geben.
fn answer(f: &Form, op: &gio::MountOperation) {
    let anonymous = f.guest.as_ref().is_some_and(|g| g.is_active());
    op.set_anonymous(anonymous);
    if !anonymous {
        op.set_username(Some(f.user.text().as_str()));
        op.set_domain(Some(f.domain.text().as_str()));
        op.set_password(Some(f.password.text().as_str()));
    }
    op.set_password_save(match f.remember.selected() {
        0 => gio::PasswordSave::Never,
        1 => gio::PasswordSave::ForSession,
        _ => gio::PasswordSave::Permanently,
    });
    op.reply(gio::MountOperationResult::Handled);
}

fn operation(state: &Rc<State>) -> gio::MountOperation {
    let op = gio::MountOperation::new();
    let st = Rc::downgrade(state);
    op.connect_ask_password(move |op, message, user, domain, flags| {
        // Sonst antwortet der Standard-Handler von GMountOperation gleich danach mit „nicht behandelt“
        op.stop_signal_emission_by_name("ask-password");
        let Some(st) = st.upgrade() else {
            op.reply(gio::MountOperationResult::Aborted);
            return;
        };
        let n = st.asked.get() + 1;
        st.asked.set(n);
        match st.form() {
            // Neuer Versuch nach abgelehnter Anmeldung: gleich mit den neuen Eingaben antworten
            Some(f) if st.resubmit.replace(false) => answer(&f, op),
            // Erneut gefragt, während der Dialog wartet: Anmeldung abgelehnt
            Some(f) => {
                st.pending.replace(Some(op.clone()));
                show_rejected(&f);
                test_answer(&st, &f);
            }
            None => {
                let f = build(&st, user, domain, flags);
                if n > 1 {
                    f.error.set_visible(true);
                }
                if !message.is_empty() {
                    f.dialog.set_tooltip_text(Some(message));
                }
                st.form.replace(Some(f.clone()));
                st.pending.replace(Some(op.clone()));
                f.dialog.present(st.parent.as_ref());
                test_answer(&st, &f);
            }
        }
    });

    let st = Rc::downgrade(state);
    // (in gio-rs ohne fertige Verbindung: Liste der Antworten als GStrv)
    op.connect_local("ask-question", false, move |args| {
        let op = args[0].get::<gio::MountOperation>().ok()?;
        op.stop_signal_emission_by_name("ask-question");
        let message = args[1].get::<String>().unwrap_or_default();
        let choices: Vec<String> = args[2].get::<glib::StrV>().map(|v| v.iter().map(|s| s.to_string()).collect()).unwrap_or_default();
        let (heading, body) = match message.split_once('\n') {
            Some((h, b)) => (h.to_string(), b.trim().to_string()),
            None => (message.to_string(), String::new()),
        };
        let d = adw::AlertDialog::new(Some(&heading), (!body.is_empty()).then_some(body.as_str()));
        for (i, c) in choices.iter().enumerate() {
            d.add_response(&i.to_string(), c);
        }
        d.add_response("abort", &tr!("action-cancel"));
        d.set_close_response("abort");
        d.connect_response(None, move |_, r| match r.parse::<i32>() {
            Ok(i) => {
                op.set_choice(i);
                op.reply(gio::MountOperationResult::Handled);
            }
            Err(_) => op.reply(gio::MountOperationResult::Aborted),
        });
        let parent = st.upgrade().and_then(|s| s.parent.clone());
        d.present(parent.as_ref());
        None
    });

    let st = Rc::downgrade(state);
    op.connect_aborted(move |_| {
        if let Some(st) = st.upgrade() {
            st.pending.replace(None);
            let _ = st.finish(Ok(()));
        }
    });
    op
}

fn build(st: &Rc<State>, user: &str, domain: &str, flags: gio::AskPasswordFlags) -> Form {
    use gio::AskPasswordFlags as F;
    let dialog = adw::Dialog::builder().title(tr!("login-title")).content_width(440).build();
    let cancel = gtk::Button::with_label(&tr!("action-cancel"));
    let go = gtk::Button::with_label(&tr!("action-connect"));
    go.add_css_class("suggested-action");
    let header = adw::HeaderBar::builder().show_start_title_buttons(false).show_end_title_buttons(false).build();
    header.pack_start(&cancel);
    header.pack_end(&go);

    let body = gtk::Box::new(gtk::Orientation::Vertical, 14);
    body.add_css_class("dm-login");

    // Kopf: wohin
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let chip = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    chip.add_css_class("dm-login-chip");
    chip.set_valign(gtk::Align::Center);
    chip.set_hexpand(false);
    let icon = gtk::Image::from_icon_name("network-server-symbolic");
    icon.set_pixel_size(22);
    icon.set_hexpand(true);
    chip.append(&icon);
    head.append(&chip);
    let col = gtk::Box::new(gtk::Orientation::Vertical, 2);
    col.set_valign(gtk::Align::Center);
    let name = gtk::Label::builder().label(&st.header.name).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).build();
    name.add_css_class("dm-login-name");
    col.append(&name);
    if !st.header.detail.is_empty() {
        let detail = gtk::Label::builder()
            .label(&st.header.detail)
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .build();
        detail.add_css_class("dim-label");
        col.append(&detail);
    }
    head.append(&col);
    body.append(&head);

    // Mit Benutzerkonto / Als Gast
    let guest = if flags.contains(F::ANONYMOUS_SUPPORTED) {
        let seg = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        seg.add_css_class("linked");
        seg.set_homogeneous(true);
        let account = gtk::ToggleButton::with_label(&tr!("login-account"));
        let guest = gtk::ToggleButton::with_label(&tr!("login-guest"));
        guest.set_group(Some(&account));
        account.set_active(true);
        seg.append(&account);
        seg.append(&guest);
        body.append(&seg);
        Some(guest)
    } else {
        None
    };

    let fields = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
    list.add_css_class("boxed-list");
    let user_row = adw::EntryRow::builder().title(tr!("login-user")).text(user).build();
    let domain_row = adw::EntryRow::builder().title(tr!("login-domain")).text(domain).build();
    let password = adw::PasswordEntryRow::builder().title(tr!("login-password")).build();
    user_row.set_visible(flags.contains(F::NEED_USERNAME));
    domain_row.set_visible(flags.contains(F::NEED_DOMAIN));
    password.set_visible(flags.contains(F::NEED_PASSWORD) || !flags.intersects(F::NEED_USERNAME | F::NEED_DOMAIN));
    list.append(&user_row);
    list.append(&domain_row);
    list.append(&password);
    fields.append(&list);
    body.append(&fields);

    // Fehler (nach abgelehnter Anmeldung)
    let error = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    error.add_css_class("dm-login-error");
    error.append(&gtk::Image::from_icon_name("dialog-warning-symbolic"));
    let ecol = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let etitle = gtk::Label::builder().label(tr!("login-rejected")).xalign(0.0).build();
    etitle.add_css_class("heading");
    let error_text = gtk::Label::builder().label(tr!("login-rejected-body")).xalign(0.0).wrap(true).build();
    ecol.append(&etitle);
    ecol.append(&error_text);
    error.append(&ecol);
    error.set_visible(false);
    body.append(&error);

    // Passwort merken
    let remember = adw::ComboRow::builder()
        .title(tr!("login-remember"))
        .subtitle(tr!("login-remember-sub"))
        .model(&gtk::StringList::new(&[
            &tr!("login-remember-no"),
            &tr!("login-remember-session"),
            &tr!("login-remember-always"),
        ]))
        .selected(2)
        .build();
    crate::access::combo_arrow(&remember);
    let rlist = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
    rlist.add_css_class("boxed-list");
    rlist.append(&remember);
    rlist.set_visible(flags.contains(F::SAVING_SUPPORTED));
    body.append(&rlist);

    let hint = gtk::Label::builder().label(tr!("login-hint")).xalign(0.0).build();
    hint.add_css_class("dim-label");
    hint.add_css_class("caption");
    body.append(&hint);

    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&header);
    tv.set_content(Some(&body));
    dialog.set_child(Some(&tv));
    dialog.set_default_widget(Some(&go));

    let form = Form {
        dialog: dialog.clone(),
        go: go.clone(),
        guest: guest.clone(),
        user: user_row.clone(),
        domain: domain_row.clone(),
        password: password.clone(),
        remember,
        error,
        fields: fields.clone(),
        busy: Rc::new(Cell::new(false)),
    };
    if let Some(g) = &guest {
        let f = fields.downgrade();
        g.connect_toggled(move |g| {
            if let Some(f) = f.upgrade() {
                f.set_sensitive(!g.is_active());
            }
        });
    }

    let w = Rc::downgrade(st);
    let submit = move || {
        if let Some(st) = w.upgrade() {
            st.submit();
        }
    };
    let s = submit.clone();
    go.connect_clicked(move |_| s());
    for e in [user_row.upcast_ref::<adw::EntryRow>(), domain_row.upcast_ref(), password.upcast_ref()] {
        let s = submit.clone();
        e.connect_entry_activated(move |_| s());
    }
    let d = dialog.downgrade();
    cancel.connect_clicked(move |_| {
        if let Some(d) = d.upgrade() {
            d.close();
        }
    });
    let w = Rc::downgrade(st);
    dialog.connect_closed(move |_| {
        if let Some(st) = w.upgrade() {
            st.closed();
        }
    });
    // Fokus: erstes leeres Feld
    let focus: gtk::Widget = if user_row.is_visible() && user_row.text().is_empty() {
        user_row.clone().upcast()
    } else {
        password.clone().upcast()
    };
    glib::idle_add_local_once(move || {
        focus.grab_focus();
    });
    form
}

fn set_busy(f: &Form, busy: bool) {
    f.go.set_sensitive(!busy);
    f.go.set_label(&if busy { tr!("login-busy") } else { tr!("action-connect") });
    f.fields.set_sensitive(!busy && !f.guest.as_ref().is_some_and(|g| g.is_active()));
    if let Some(g) = &f.guest {
        g.parent().inspect(|p| p.set_sensitive(!busy));
    }
}

/// Prüfhilfe `DM_ANMELDEN="benutzer|passwort[|domäne]"`, mehrere Versuche mit „;“ getrennt, „gast“ bzw.
/// „abbrechen“. Gemerkt wird dabei nie (kein Eintrag im echten Schlüsselbund).
fn test_answer(st: &Rc<State>, form: &Form) {
    let next = {
        let mut a = st.answers.borrow_mut();
        if a.is_empty() {
            return;
        }
        a.remove(0)
    };
    let form = form.clone();
    let ms = std::env::var("DM_ANMELDEN_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(400);
    glib::timeout_add_local_once(std::time::Duration::from_millis(ms), move || {
        form.remember.set_selected(0);
        match next.as_str() {
            "abbrechen" => {
                form.dialog.close();
            }
            "gast" => {
                if let Some(g) = &form.guest {
                    g.set_active(true);
                }
                form.go.emit_clicked();
            }
            s => {
                let mut p = s.split('|');
                form.user.set_text(p.next().unwrap_or(""));
                form.password.set_text(p.next().unwrap_or(""));
                if let Some(d) = p.next() {
                    form.domain.set_text(d);
                }
                form.go.emit_clicked();
            }
        }
    });
}
