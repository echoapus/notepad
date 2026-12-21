// 與 ui/src/bridge.rs 的對照表一致
function shortcutCommand(event) {
    const key = event.key.toLowerCase();
    if (key === 'tab') return event.shiftKey ? 'previous-tab' : 'next-tab';
    if (key === '=' || key === '+') return 'font-larger';
    if (key === '-') return 'font-smaller';
    if (key === '0') return 'font-reset';
    return (event.shiftKey
        ? { f: 'focus-search', n: 'new-board', t: 'reopen-tab' }
        : { n: 'new-note', w: 'close-tab', '\\': 'toggle-sidebar' })[key];
}

window.addEventListener('keydown', event => {
    if (event.isComposing || event.keyCode === 229 || !event.ctrlKey || event.altKey || event.metaKey) return;
    const key = event.key.toLowerCase();
    const command = shortcutCommand(event);
    const action = command ? `notepad:command:${command}`
        : key === 'o' && !event.shiftKey ? 'notepad:quick-open'
        : key === 'p' && !event.shiftKey ? 'notepad:toggle-preview'
        : key === 's' && event.shiftKey ? 'notepad:sync-now' : null;
    if (action) {
        event.preventDefault();
        if (!event.repeat || key === 'tab' || command?.startsWith('font-')) window.parent.postMessage(action, '*');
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
    } else if ((event.type === 'click' || event.button === 1) &&
        ['http:', 'https:', 'mailto:'].includes(link.protocol) && link.origin !== page.origin) {
        window.parent.postMessage({ openExternal: link.href }, '*');
    }
}

document.addEventListener('click', handleLink);
document.addEventListener('auxclick', handleLink);
window.addEventListener('message', event => {
    if (event.source !== window.parent) return;
    if (event.data === 'notepad:print-preview') window.print();
    const heading = event.data?.showHeading;
    if (Number.isInteger(heading)) {
        document.querySelectorAll('h1, h2, h3, h4, h5, h6')[heading]?.scrollIntoView();
    }
});
