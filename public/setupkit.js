// LavaCrab SetupKit: small enhancements on top of pages that work without JavaScript.
//
// With toasts on, forms are sent in the background: a loading toast appears at once, the next
// page replaces this one in place, and the same toast morphs into how the step went. Without
// JavaScript, or if the request fails, the form posts the ordinary way.

const TOKEN_LENGTH = 20;

const settings = JSON.parse(document.getElementById('sk-toasts')?.textContent ?? 'null');
const ding = settings ? await import('./ding.js') : null;

if (ding) {
    ding.mountToaster({ position: settings.position, theme: settings.theme, labels: settings.labels });
}

/** What the server asked `page` to announce, if anything. */
function noticeOf(page) {
    return JSON.parse(page.getElementById('sk-toasts')?.textContent ?? 'null')?.show ?? null;
}

/** Shows `notice`, morphing the `pending` toast into it if one is given. */
function announce(notice, pending) {
    if (!ding) {
        return;
    }
    if (!notice) {
        if (pending) ding.toast.dismiss(pending);
        return;
    }
    if (pending) {
        ding.toast.update(pending, { type: notice.type, title: notice.title, description: notice.description ?? '' });
    } else {
        ding.toast[notice.type](notice.title, { description: notice.description ?? undefined });
    }
}

// Groups the setup token as XXXXX-XXXXX-XXXXX-XXXXX and enables the button once it's whole.
function enhanceToken(root) {
    const token = root.querySelector('[data-token]');
    if (!token) {
        return;
    }
    const field = token.closest('.sk-field');
    const counter = root.querySelector('[data-token-count]');
    const submit = token.form.querySelector('button[type="submit"]');

    const update = () => {
        const characters = token.value
            .toUpperCase()
            .replace(/[^A-Z0-9]/g, '')
            .slice(0, TOKEN_LENGTH);
        const grouped = (characters.match(/.{1,5}/g) ?? []).join('-');
        if (token.value !== grouped) {
            token.value = grouped;
        }

        const complete = characters.length === TOKEN_LENGTH;
        counter.textContent = counter.dataset.template.replace(':count', characters.length);
        field.classList.toggle('is-complete', complete);
        submit.disabled = !complete;
    };

    // A rejected token stops looking wrong as soon as the visitor changes it.
    const rejected = token.value;
    const clearError = () => {
        if (token.value === rejected || !field.classList.contains('has-error')) {
            return;
        }
        field.classList.remove('has-error');
        token.removeAttribute('aria-invalid');
        root.querySelector('#token-error')?.remove();
    };

    token.addEventListener('input', () => {
        update();
        clearError();
    });
    update();
}

// The language menu: search as you type, arrow keys, and Escape to close.
function enhanceLanguageMenu(root) {
    const menu = root.querySelector('[data-language-menu]');
    if (!menu) {
        return;
    }
    const search = menu.querySelector('[data-language-search]');
    const input = search.querySelector('input');
    const items = [...menu.querySelectorAll('[data-language]')];
    const empty = menu.querySelector('[data-language-empty]');
    const visibleLinks = () => items.filter((item) => !item.hidden).map((item) => item.querySelector('a'));

    search.hidden = false;

    const filter = () => {
        const query = input.value.trim().toLowerCase();
        items.forEach((item) => {
            item.hidden = query !== '' && !item.dataset.language.includes(query);
        });
        empty.hidden = visibleLinks().length > 0;
    };

    menu.addEventListener('toggle', () => {
        if (menu.open) {
            input.value = '';
            filter();
            input.focus();
        }
    });

    input.addEventListener('input', filter);

    menu.addEventListener('keydown', (event) => {
        const links = visibleLinks();
        const position = links.indexOf(document.activeElement);

        if (event.key === 'Escape' && menu.open) {
            event.preventDefault();
            menu.open = false;
            menu.querySelector('summary').focus();
        } else if (event.key === 'ArrowDown') {
            event.preventDefault();
            links[Math.min(position + 1, links.length - 1)]?.focus();
        } else if (event.key === 'ArrowUp') {
            event.preventDefault();
            (position <= 0 ? input : links[position - 1]).focus();
        } else if (event.key === 'Enter' && document.activeElement === input) {
            event.preventDefault();
            links[0]?.click();
        }
    });
}

// A click outside the language menu closes it; one listener serves every page.
document.addEventListener('click', (event) => {
    const menu = document.querySelector('[data-language-menu]');
    if (menu?.open && !menu.contains(event.target)) {
        menu.open = false;
    }
});

// Lets the visitor check a password before submitting it.
function enhancePasswords(root) {
    root.querySelectorAll('[data-reveal]').forEach((button) => {
        const input = root.querySelector(`#${CSS.escape(button.dataset.reveal)}`);
        button.hidden = false;
        button.addEventListener('click', () => {
            const showing = input.type === 'text';
            input.type = showing ? 'password' : 'text';
            button.textContent = showing ? button.dataset.show : button.dataset.hide;
            button.setAttribute('aria-pressed', String(!showing));
            input.focus();
        });
    });
}

// Shows that a step is running, since migrations can take a while.
function enhanceForms(root) {
    root.querySelectorAll('form[data-busy]').forEach((form) => {
        form.addEventListener('submit', (event) => {
            // One request at a time: a second press would race the first to the page.
            if (form.dataset.sending) {
                event.preventDefault();
                return;
            }
            form.dataset.sending = 'true';
            const button = form.querySelector('button[type="submit"]');
            form.querySelectorAll('[data-reveal]').forEach((reveal) => {
                root.querySelector(`#${CSS.escape(reveal.dataset.reveal)}`).type = 'password';
            });
            if (button) {
                button.disabled = true;
                button.classList.add('is-busy');
                button.querySelector('.sk-button-label').textContent = form.dataset.busy;
            }

            if (ding && window.fetch) {
                event.preventDefault();
                send(form);
            }
        });
    });
}

/** Posts `form` in the background and swaps in the page that comes back. */
async function send(form) {
    const pending = ding.toast.loading(form.dataset.busy, { id: 'setupkit' });
    let response;
    try {
        response = await fetch(form.action, {
            method: 'POST',
            body: new URLSearchParams(new FormData(form)),
            credentials: 'same-origin',
        });
    } catch {
        ding.toast.dismiss(pending);
        HTMLFormElement.prototype.submit.call(form);
        return;
    }

    const page = new DOMParser().parseFromString(await response.text(), 'text/html');
    if (!page.querySelector('.sk-frame')) {
        // Not a wizard page, such as the application after setup: go there for real.
        ding.toast.dismiss(pending);
        window.location.assign(response.url);
        return;
    }

    if (response.url !== window.location.href) {
        history.pushState(null, '', response.url);
    }
    const notice = noticeOf(page);
    swap(page);
    announce(notice, pending);
}

/** Replaces this page's wizard with the one in `page`, keeping the toaster in place. */
function swap(page) {
    document.title = page.title;
    document.documentElement.lang = page.documentElement.lang;
    for (const name of ['data-scheme', 'data-rail', 'data-page']) {
        document.body.setAttribute(name, page.body.getAttribute(name) ?? '');
    }
    document.getElementById('sk-toasts')?.replaceWith(page.getElementById('sk-toasts') ?? '');

    const frame = document.adoptNode(page.querySelector('.sk-frame'));
    document.querySelector('.sk-frame').replaceWith(frame);
    enhance(frame);

    const focus = frame.querySelector('[aria-invalid="true"], [autofocus]') ?? frame.querySelector('.sk-title');
    if (focus) {
        if (!focus.matches('input, select, textarea, button, a')) focus.tabIndex = -1;
        focus.focus({ preventScroll: true });
    }
    window.scrollTo({ top: 0 });
}

function enhance(root) {
    enhanceToken(root);
    enhanceLanguageMenu(root);
    enhancePasswords(root);
    enhanceForms(root);
}

// The address changed under a swapped page; load what it points to.
window.addEventListener('popstate', () => window.location.reload());

// Coming back to a page the browser kept in memory would show a form still busy; start it fresh.
window.addEventListener('pageshow', (event) => {
    if (event.persisted) window.location.reload();
});

enhance(document);
announce(noticeOf(document));
