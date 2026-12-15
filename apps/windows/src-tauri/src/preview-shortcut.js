window.addEventListener('keydown', event => {
    if (event.isComposing || !event.ctrlKey || event.altKey || event.metaKey) return;
    const key = event.key.toLowerCase();
    const action = key === 'o' && !event.shiftKey ? 'notepad:quick-open'
        : key === 'f' && event.shiftKey ? 'notepad:focus-search'
        : key === 'p' && !event.shiftKey ? 'notepad:toggle-preview'
        : key === 's' && event.shiftKey ? 'notepad:sync-now' : null;
    if (action) {
        event.preventDefault();
        if (!event.repeat) window.parent.postMessage(action, '*');
    }
});

function handleLink(event) {
    const link = event.target?.closest?.('a[href]');
    if (!link) return;
    const page = window.location;
    if (link.hash && link.protocol === page.protocol && link.origin === page.origin &&
        link.pathname === page.pathname && link.search === page.search &&
        !link.target && !link.hasAttribute('download') && event.type === 'click' &&
        !event.ctrlKey && !event.metaKey && !event.shiftKey && !event.altKey) return;

    event.preventDefault();
    if (event.type === 'click' && link.protocol === 'notepad-note:') {
        const id = link.href.slice('notepad-note:'.length);
        if (id.length === 26 && /^[0-7][0-9A-HJKMNP-TV-Z]{25}$/.test(id)) {
            window.parent.postMessage({ openNote: id }, '*');
        }
    }
}

document.addEventListener('click', handleLink);
document.addEventListener('auxclick', handleLink);
window.addEventListener('message', event => {
    if (event.source === window.parent && event.data === 'notepad:print-preview') {
        window.print();
    }
});
