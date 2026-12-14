window.addEventListener('keydown', event => {
    if (event.isComposing || !event.ctrlKey || event.altKey || event.metaKey) return;
    const key = event.key.toLowerCase();
    const action = key === 'p' && !event.shiftKey ? 'notepad:toggle-preview'
        : key === 's' && event.shiftKey ? 'notepad:sync-now' : null;
    if (action) {
        event.preventDefault();
        if (!event.repeat) window.parent.postMessage(action, '*');
    }
});
