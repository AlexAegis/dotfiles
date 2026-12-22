var kwinSuffix = / <[0-9]+>$/;
var isShown = false;

function matchesCaption(caption) {
    if (typeof caption !== "string") {
        return false;
    }
    var plain = caption.replace(kwinSuffix, "");
    for (var i = 0; i < captions.length; i++) {
        if (caption === captions[i] || plain === captions[i]) {
            return true;
        }
    }
    return false;
}

function isList(window) {
    return window.normalWindow && matchesCaption(window.caption);
}

function show(window) {
    if (isShown || !isList(window)) {
        return;
    }
    isShown = true;
    window.minimized = false;
    if (!window.onAllDesktops) {
        window.desktops = [workspace.currentDesktop];
    }
    workspace.activeWindow = window;
}

workspace.stackingOrder.forEach(show);
if (!isShown) {
    workspace.windowAdded.connect(function (window) {
        show(window);
        window.captionChanged.connect(function () {
            show(window);
        });
    });
}
