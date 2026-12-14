window.addEventListener('keydown', event => {
    if (!event.isComposing && event.ctrlKey && !event.altKey && !event.shiftKey &&
        !event.metaKey && event.key.toLowerCase() === 'p') {
        event.preventDefault();
        if (!event.repeat) {
            window.parent.postMessage('notepad:toggle-preview', '*');
        }
    }
});
