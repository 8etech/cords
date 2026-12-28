pragma ComponentBehavior: Bound
import Cords
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

CordsDialog {
    id: panel
    objectName: "conversationFinder"
    required property Controller desktop
    required property string contextScope
    property string sourceScope: ""
    property bool switching: false
    property string token: ""
    property string discardToken: ""
    property string author: ""
    property string authorName: ""
    property var choices: []
    readonly property bool matches: !!token && token === desktop.state.searchToken
    readonly property bool running: matches && !!desktop.state.searchRunning
    readonly property var results: matches ? desktop.state.searchHits || [] : []
    signal navigating()
    title: switching ? "Switch conversation" : "Search local history"
    width: Math.min(660, parent ? parent.width - 32 : 660)
    onContextScopeChanged: if (sourceScope && sourceScope !== contextScope) close()
    onOpened: {
        input.forceActiveFocus();
        input.selectAll();
    }
    function forget() {
        const old = token;
        token = "";
        if (!old) return;
        discardToken = old;
        discardPending();
    }
    function discardPending() {
        if (!discardToken || desktop.busy) return;
        const old = discardToken;
        discardToken = "";
        if (desktop.state.searchToken === old) desktop.searchPage(old, false);
    }
    function begin(quick, initial) {
        sourceScope = contextScope;
        switching = quick;
        scope.currentIndex = 0;
        input.text = initial;
        open();
        refreshChoices();
    }
    onClosed: {
        forget();
        sourceScope = "";
        input.clear();
        choices = [];
        author = "";
        authorName = "";
        pins.checked = false;
        files.checked = false;
    }
    function refreshChoices() {
        if (!switching || !sourceScope || sourceScope !== contextScope) return;
        const found = [];
        const needle = input.text.trim().toLowerCase();
        for (const server of [false, true]) {
            const model = server ? desktop.servers : desktop.channels;
            for (let i = 0; i < model.count; ++i) {
                const row = model.get(i);
                if (row.archived) continue;
                const name = row.name || row.origin || "";
                const unread = Number(server ? row.unreadCount : row.unread) || 0;
                const mentions = Number(row.mentions) || 0;
                if (!(name + " " + (row.origin || "")).toLowerCase().includes(needle)) continue;
                if (scope.currentIndex === 1 && !unread) continue;
                if (scope.currentIndex === 2 && !mentions) continue;
                if (scope.currentIndex === 3 && !row.savedPlace) continue;
                if (scope.currentIndex === 4 && !server) continue;
                if (scope.currentIndex === 5 && !row.favorite) continue;
                const detail = server ? row.origin : (row.mode === "public" ? "Public" : "Encrypted") + " · " + row.id.slice(-8);
                found.push({ id: row.id, server: server, name: name, detail: detail, favorite: !!row.favorite, saved: row.savedPlace || "",
                    unread: unread, mentions: mentions, rank: mentions ? 0 : unread ? 1 : row.favorite ? 2 : row.savedPlace ? 3 : 4 });
            }
        }
        found.sort((a, b) => a.rank - b.rank || (a.server === b.server ? 0 : a.server ? 1 : -1));
        choices = found;
    }
    Connections {
        target: panel.desktop
        function onStateChanged() {
            if (!panel.desktop.state.unlocked && panel.sourceScope) panel.close();
            else if (panel.visible) panel.refreshChoices();
            if (panel.discardToken) Qt.callLater(panel.discardPending);
            if (panel.token && !panel.matches && !panel.desktop.busy) {
                panel.author = "";
                panel.authorName = "";
            }
        }
    }
    function run() {
        if (desktop.busy || switching || !sourceScope || sourceScope !== contextScope) return;
        if (!input.text.trim() && !author && !pins.checked && !files.checked) return;
        token = desktop.newId();
        desktop.findPosts(token, input.text, author, scope.currentIndex === 1, pins.checked, files.checked);
    }
    function move(delta) {
        if (!list.count) return;
        list.currentIndex = Math.max(0, Math.min(list.count - 1, list.currentIndex + delta));
        list.positionViewAtIndex(list.currentIndex, ListView.Contain);
    }
    function choose(index) {
        if (desktop.busy || sourceScope !== contextScope || index < 0 || index >= list.count) return;
        if (switching) {
            const item = choices[index];
            if (item.server) desktop.selectServer(item.id);
            else if (scope.currentIndex === 3 && item.saved) desktop.openSaved(item.id, item.saved);
            else desktop.selectChannel(item.id);
        } else {
            if (!matches || running) return;
            desktop.openHit(token, index);
        }
        navigating();
        close();
    }
    ColumnLayout {
        width: parent.width
        spacing: 10
        RowLayout {
            Layout.fillWidth: true
            CordsField {
                id: input
                objectName: "finderInput"
                Layout.fillWidth: true
                maximumLength: 256
                placeholderText: panel.switching ? "Channel name or server address"
                    : scope.currentIndex === 1 ? "Search " + (panel.desktop.state.origin || "this server")
                    : "Search #" + (panel.desktop.channels.get(panel.desktop.channels.indexOf(panel.desktop.state.route || "")).name || "this channel")
                Accessible.name: placeholderText
                onTextEdited: {
                    panel.forget();
                    panel.refreshChoices();
                }
                onAccepted: {
                    if (panel.switching || panel.matches && list.count) panel.choose(list.currentIndex);
                    else panel.run();
                }
                Keys.onDownPressed: panel.move(1)
                Keys.onUpPressed: panel.move(-1)
            }
            CordsComboBox {
                id: scope
                objectName: "finderScope"
                Accessible.name: panel.switching ? "Filter conversations" : "Search scope"
                model: panel.switching ? ["All", "Unread", "Mentions", "Saved places", "Servers", "Favorites"] : ["This channel", "This server"]
                Layout.preferredWidth: 156
                onActivated: {
                    panel.forget();
                    panel.refreshChoices();
                }
            }
        }
        RowLayout {
            visible: !panel.switching
            Layout.fillWidth: true
            CordsButton {
                text: panel.author ? "From " + panel.authorName + " ×" : "My posts"
                Layout.maximumWidth: 195
                selected: !!panel.author
                onClicked: {
                    panel.forget();
                    panel.author = panel.author ? "" : panel.desktop.state.account;
                    panel.authorName = panel.author ? "me" : "";
                }
            }
            CordsButton {
                id: pins
                text: "Pinned"
                checkable: true
                selected: checked
                onClicked: panel.forget()
            }
            CordsButton {
                id: files
                objectName: "withFiles"
                text: "With files"
                checkable: true
                selected: checked
                help: "Find posts with attachments without downloading them"
                onClicked: panel.forget()
            }
            Item { Layout.fillWidth: true }
            CordsButton {
                objectName: "runHistorySearch"
                text: panel.running ? "Stop" : "Search"
                primary: true
                enabled: !panel.desktop.busy && (!!input.text.trim() || !!panel.author || pins.checked || files.checked)
                onClicked: panel.running ? panel.forget() : panel.run()
            }
        }
        CordsLabel {
            color: Theme.secondary
            Layout.fillWidth: true
            text: panel.switching ? "Mentions and unread conversations appear first. Use ↑ ↓ and Enter."
                : "Only readable posts stored on this device. Older or offline history may be missing. Newest first within each channel."
        }
        ListView {
            id: list
            objectName: "finderResults"
            Layout.fillWidth: true
            Layout.preferredHeight: Math.max(90, Math.min(360, panel.parent ? panel.parent.height - 330 : 300))
            clip: true
            model: panel.switching ? panel.choices : panel.results
            keyNavigationEnabled: true
            onCountChanged: if (count && (currentIndex < 0 || currentIndex >= count)) currentIndex = 0
            Keys.onReturnPressed: panel.choose(currentIndex)
            ScrollBar.vertical: ScrollBar {}
            delegate: RowLayout {
                id: line
                required property var modelData
                required property int index
                width: list.width - 14
                readonly property var hit: modelData
                readonly property string heading: panel.switching
                    ? (hit.server ? "Server · " : hit.favorite ? "★ # " : "# ") + hit.name
                        + (hit.mentions ? "   @" + hit.mentions : "") + (hit.unread ? "   " + hit.unread + " unread" : "")
                        + (hit.saved ? "   · Saved" : "")
                    : "# " + hit.channel + "   · " + hit.author + "   · " + new Date(hit.timestamp * 1000).toLocaleString()
                        + (hit.pinned ? "   · Pinned" : "")
                CordsButton {
                    Layout.fillWidth: true
                    quiet: true
                    selected: line.index === list.currentIndex
                    text: line.heading
                    Accessible.name: line.heading + ", " + (panel.switching ? line.hit.detail : line.hit.excerpt)
                    contentItem: Column {
                        spacing: 3
                        CordsLabel {
                            width: parent.width
                            text: line.heading
                            font.bold: true
                            maximumLineCount: 1
                            elide: Text.ElideRight
                        }
                        CordsLabel {
                            width: parent.width
                            text: panel.switching ? line.hit.detail : line.hit.excerpt
                            color: Theme.secondary
                            maximumLineCount: 2
                            elide: Text.ElideRight
                        }
                    }
                    onClicked: panel.choose(line.index)
                }
                CordsButton {
                    visible: !panel.switching && !panel.author
                    text: "Author"
                    help: "Filter by this account"
                    Accessible.name: "Filter by " + (line.hit.author || "")
                    enabled: !panel.desktop.busy
                    onClicked: {
                        panel.author = line.hit.account;
                        panel.authorName = line.hit.author;
                        panel.run();
                    }
                }
            }
            CordsLabel {
                anchors.centerIn: parent
                width: parent.width - 20
                horizontalAlignment: Text.AlignHCenter
                visible: !list.count
                text: panel.switching ? "No matching conversations"
                    : panel.running ? "Searching verified history…"
                    : panel.matches ? "No more matching local posts"
                    : panel.token && !panel.desktop.busy ? "History or access changed. Search again."
                    : "Enter text or select a filter to search"
            }
        }
        RowLayout {
            Layout.fillWidth: true
            CordsButton {
                visible: panel.matches && !!panel.desktop.state.searchMore
                enabled: !panel.desktop.busy
                text: "Next results"
                onClicked: panel.desktop.searchPage(panel.token, true)
            }
            Item { Layout.fillWidth: true }
            CordsButton { text: "Close"; onClicked: panel.close() }
        }
    }
}
