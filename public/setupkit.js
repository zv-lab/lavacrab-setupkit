// LavaCrab SetupKit: small enhancements on top of pages that work without JavaScript.
(() => {
    const TOKEN_LENGTH = 20;

    // Groups the setup token as XXXXX-XXXXX-XXXXX-XXXXX and enables the button once it's whole.
    const token = document.querySelector('[data-token]');
    if (token) {
        const field = token.closest('.sk-field');
        const counter = document.querySelector('[data-token-count]');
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
            document.getElementById('token-error')?.remove();
        };

        token.addEventListener('input', () => {
            update();
            clearError();
        });
        update();
    }

    // The language menu: search as you type, arrow keys, and Escape or a click outside to close.
    const menu = document.querySelector('[data-language-menu]');
    if (menu) {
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

        document.addEventListener('click', (event) => {
            if (menu.open && !menu.contains(event.target)) {
                menu.open = false;
            }
        });
    }

    // Lets the visitor check a password before submitting it.
    document.querySelectorAll('[data-reveal]').forEach((button) => {
        const input = document.getElementById(button.dataset.reveal);
        button.hidden = false;
        button.addEventListener('click', () => {
            const showing = input.type === 'text';
            input.type = showing ? 'password' : 'text';
            button.textContent = showing ? button.dataset.show : button.dataset.hide;
            button.setAttribute('aria-pressed', String(!showing));
            input.focus();
        });
    });

    // Shows that a step is running, since migrations can take a while.
    document.querySelectorAll('form[data-busy]').forEach((form) => {
        form.addEventListener('submit', () => {
            const button = form.querySelector('button[type="submit"]');
            if (!button) {
                return;
            }
            form.querySelectorAll('[data-reveal]').forEach((reveal) => {
                document.getElementById(reveal.dataset.reveal).type = 'password';
            });
            button.disabled = true;
            button.classList.add('is-busy');
            button.querySelector('.sk-button-label').textContent = form.dataset.busy;
        });
    });
})();
