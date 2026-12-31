pragma ComponentBehavior: Bound
import Cords
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Dialogs
import QtQuick.Layouts

Item {
    id: shell
    required property Controller desktop
    property bool showMembers: desktop.state.preferences ? desktop.state.preferences.showMembers : true
    readonly property bool activityReady: !!desktop.state.connected && !!desktop.liveActivity.ready
    readonly property string admissionAction: desktop.state.ownership === "UNCLAIMED" ? "Claim server…"
        : desktop.state.admission === "active" ? (desktop.state.connected ? "Authenticate again" : "Reconnect")
        : desktop.state.admission === "pending" ? "Check approval status"
        : desktop.state.admission === "rejected" ? "Submit a new request" : "Request admission"
    function handleAdmission() {
        if (desktop.state.ownership === "UNCLAIMED")
            serverClaim.open();
        else if (desktop.state.admission === "active" && !desktop.state.connected)
            desktop.synchronize();
        else
            desktop.authenticate();
    }
    property bool showInfo: false
    property bool showSettings: false
    property bool showAdmin: false
    property var channel: ({})
    property string search: ""
    // Only the unlocked shell presents composer text. Rust seals durable edits.
    ComposerDrafts { id: drafts }
    property string editingScope: ""
    property bool restoringDraft: false
    property int matchingMessages: 0
    function activityLabel(unread, mentions) {
        if (!unread) return "";
        return ", " + unread + " unread" + (mentions ? ", " + mentions + (mentions === 1 ? " mention" : " mentions") : "");
    }
    function updateMessageMatches() {
        const query = messageSearch.text.toLowerCase();
        if (!query) {
            matchingMessages = desktop.messages.count;
            return;
        }
        let count = 0;
        for (let index = 0; index < desktop.messages.count; ++index) {
            if (desktop.messages.get(index).body.toLowerCase().includes(query))
                ++count;
        }
        matchingMessages = count;
    }
    readonly property string draftScope: JSON.stringify([desktop.state.account || "", desktop.state.server || "", route])
    readonly property string composerRestriction: desktop.state.burned ? "This identity has been burned. Sending is unavailable." : desktop.state.revoked ? "This device has been revoked. Sending is unavailable." : desktop.state.admission === "pending" ? "Waiting for administrator approval before you can send." : desktop.state.admission === "rejected" ? "Your membership request was denied. Submit a new request to join." : !route ? "Choose a channel to write a message." : channel.retired ? "This archived channel is read-only." : channel.permissionsKnown && !channel.canSendMessages ? "You do not have permission to send messages in this channel." : channel.acknowledgement ? "Acknowledge this channel's public successor before sending." : channel.mode === "encrypted" && !channel.joined ? "Secure access is not ready on this device. Waiting for authorization." : ""
    function restoreDraft() {
        if (editingScope === draftScope)
            return;
        // A chooser belongs to the navigation that opened it, even if the
        // user later returns to the same channel.
        chooseAttachmentFiles.contextScope = "";
        saveAttachmentFile.contextScope = "";
        chooseAttachmentFiles.close();
        saveAttachmentFile.close();
        editingScope = draftScope;
        drafts.restore(editingScope, desktop.state.composerText || "", desktop.state.composerRevision || "");
        restoringDraft = true;
        composer.text = drafts.textFor(editingScope);
        restoringDraft = false;
        messageSearch.clear();
    }
    Component.onCompleted: restoreDraft()
    Connections {
        target: shell.desktop.messages
        function onChanged() { shell.updateMessageMatches(); }
    }
    Shortcut {
        sequence: "Ctrl+F"
        enabled: !!shell.route && !shell.settingsOpen && !finder.opened && !inbox.visible
        onActivated: {
            messageSearch.forceActiveFocus();
            messageSearch.selectAll();
        }
    }
    Shortcut {
        sequence: "Alt+C"
        enabled: !shell.settingsOpen && !finder.visible && !liveSharing.visible && !shell.desktop.busy
            && !!shell.desktop.state.unlocked && channelList.visible && channelList.count > 0
        onActivated: channelList.focusRoute()
    }
    CordsDialog {
        id: liveSharing
        objectName: "liveActivityDialog"
        onOpened: (shareAvailability.enabled ? shareAvailability : closeSharing).forceActiveFocus(Qt.TabFocusReason)
        onClosed: if (sharingButton.visible && sharingButton.enabled) sharingButton.forceActiveFocus(Qt.TabFocusReason)
        title: "Live activity"
        width: Math.min(490, shell.width - 32)
        readonly property string scope: shell.draftScope
        onScopeChanged: close()
        ColumnLayout {
            width: parent.width
            spacing: 10
            CordsLabel {
                text: shell.desktop.state.origin || ""
                Layout.fillWidth: true
                font.bold: true
            }
            CordsButton {
                id: shareAvailability
                objectName: "shareAvailability"
                text: shell.desktop.state.shareAvailability ? "Stop sharing availability" : "Share availability"
                enabled: !shell.desktop.busy && (!!shell.desktop.state.connected || !!shell.desktop.state.shareAvailability)
                selected: !!shell.desktop.state.shareAvailability
                onClicked: shell.desktop.shareActivity("", !shell.desktop.state.shareAvailability)
            }
            CordsLabel {
                Layout.fillWidth: true
                text: "Show and see availability while this server is selected and unlocked. Server members can see when you are available. Signals expire within 60 seconds. Silence means unknown. No last-seen time is sent."
            }
            CordsButton {
                objectName: "shareTyping"
                visible: !!shell.desktop.state.typingAllowed || !!shell.desktop.state.shareTyping
                text: shell.desktop.state.shareTyping ? "Stop sharing typing" : "Share typing in #" + (shell.channel.name || "")
                enabled: !shell.desktop.busy && (!!shell.desktop.state.connected || !!shell.desktop.state.shareTyping)
                selected: !!shell.desktop.state.shareTyping
                Layout.maximumWidth: parent.width
                onClicked: shell.desktop.shareActivity(shell.route, !shell.desktop.state.shareTyping)
            }
            CordsLabel {
                Layout.fillWidth: true
                text: shell.channel.mode === "encrypted" ? "Typing stays private in encrypted channels. Encrypted live signals are unavailable."
                    : shell.desktop.state.typingAllowed ? "Show and see typing in this public channel. The server and readers can see when you type. Signals expire within six seconds. Draft text stays on this device."
                    : "Select a public channel where you can send messages to share typing."
            }
            CordsLabel {
                Layout.fillWidth: true
                visible: !shell.desktop.state.connected || ((!!shell.desktop.state.shareAvailability || !!shell.desktop.state.shareTyping) && !shell.activityReady)
                text: !shell.desktop.state.connected
                    ? "Offline. Enabled sharing resumes when you reconnect. You can turn it off here."
                    : "Live activity is unavailable. Messaging uses a separate connection."
                color: Theme.secondary
            }
            CordsButton { id: closeSharing; text: "Close"; onClicked: liveSharing.close() }
        }
    }
    ConversationFinder {
        id: finder
        desktop: shell.desktop
        contextScope: shell.draftScope
        onNavigating: {
            messageSearch.clear();
            filter.clear();
            messages.followTail = false;
        }
    }
    Shortcut {
        sequence: "Ctrl+Shift+F"
        enabled: !!shell.route && !shell.settingsOpen && !finder.opened && !inbox.visible
        onActivated: finder.begin(false, messageSearch.text)
    }
    Shortcut {
        sequence: "Ctrl+K"
        enabled: !shell.settingsOpen && !finder.opened
        onActivated: finder.begin(true, "")
    }
    function continuesMessage(previous, current) {
        return !!current.account && current.account === previous.account
            && current.timestamp >= previous.timestamp && current.timestamp - previous.timestamp <= 300
            && new Date(previous.timestamp * 1000).toDateString() === new Date(current.timestamp * 1000).toDateString();
    }
    readonly property bool wide: width >= 1120
    readonly property string route: desktop.state.route || ""
    readonly property var attachmentDrafts: desktop.state.attachmentDrafts || []
    readonly property bool uploading: !!desktop.state.transferId && desktop.state.transferKind === "Uploading attachments"
    readonly property bool uploadingThisDraft: uploading && desktop.state.transferServer === desktop.state.server
        && desktop.state.transferRoute === route
    readonly property bool settingsOpen: showSettings || showAdmin
    FileDialog {
        id: chooseAttachmentFiles
        title: "Choose attachments"
        fileMode: FileDialog.OpenFiles
        property string contextScope: ""
        onAccepted: {
            if (contextScope === shell.draftScope && attachFiles.enabled && attachFiles.visible)
                shell.desktop.stageAttachments(shell.route, selectedFiles);
        }
    }
    FileDialog {
        id: saveAttachmentFile
        title: "Save attachment"
        fileMode: FileDialog.SaveFile
        property string contextScope: ""
        property string messageId: ""
        property string attachmentId: ""
        onAccepted: {
            if (contextScope === shell.draftScope)
                shell.desktop.saveAttachment(shell.route, messageId, attachmentId, selectedFile)
        }
    }
    function closeSettings() {
        if (showSettings)
            settingsPane.requestClose();
        else
            adminPane.requestClose();
    }
    Shortcut {
        sequence: "Escape"
        enabled: shell.settingsOpen && !profile.visible && !confirmation.visible && !serverClaim.visible && !settingsPane.modalOpen && !adminPane.modalOpen
        onActivated: shell.closeSettings()
    }
    Rectangle {
        anchors.fill: parent
        color: Theme.conversation
    }
    onWideChanged: {
        memberDrawer.close();
        infoDrawer.close();
    }
    function openProfile(account, anchor) {
        accountCard.openFor(account, anchor || null);
    }
    readonly property bool actionsAllowed: !!desktop.state.supportsInteractions
        && !composerRestriction && !!desktop.state.connected && !desktop.busy
    readonly property bool activityAvailable: !finder.opened && !showSettings && !showAdmin && !desktop.busy
        && !!route && channel.id === route && !!channel.firstUnread
    Shortcut {
        sequence: "Ctrl+Shift+U"
        enabled: shell.activityAvailable
        onActivated: shell.jumpTo(shell.channel.firstUnread)
    }
    Shortcut {
        sequence: "Ctrl+Shift+M"
        enabled: shell.activityAvailable && !!shell.channel.firstMention
        onActivated: shell.jumpTo(shell.channel.firstMention)
    }
    function jumpTo(id) {
        if (!id) return;
        messageSearch.clear();
        messages.followTail = false;
        if (desktop.state.historyAnchor === id) {
            Qt.callLater(messages.focusTarget);
            return;
        }
        desktop.jumpMessage(route, id);
    }
    function previewTitle(id) {
        const index = desktop.messages.indexOf(id);
        if (index < 0)
            return "Jump to earlier message · " + id.slice(-10);
        const row = desktop.messages.get(index);
        const summary = row.deleted ? "Deleted message" : (row.body || "").replace(/\s+/g, " ").trim()
            || (row.attachments?.length ? "Attachment" : "Message");
        return row.author + " · " + summary.slice(0, 100);
    }
    function confirm(title, explanation, action) {
        confirmation.title = title;
        confirmation.explanation = explanation;
        confirmation.operation = action;
        confirmation.open();
    }
    function selectCurrentChannel() {
        let selected = ({});
        for (let i = 0; i < desktop.channels.count; ++i) {
            const candidate = desktop.channels.get(i);
            if (candidate.id === route) {
                selected = candidate;
                break;
            }
        }
        channel = selected;
    }
    Connections {
        target: shell.desktop
        function onPreviewReady(image, text) {
            if (!shell.desktop.state.unlocked || shell.desktop.state.previewsAllowed === false || !shell.route || shell.settingsOpen)
                return;
            fileViewer.contextScope = shell.draftScope;
            fileImage.source = image;
            fileText.text = text;
            fileViewer.open();
        }
        function onStateChanged() {
            if (interaction.scope && (interaction.scope !== shell.draftScope || !shell.desktop.state.unlocked))
                interaction.clearContext();
            if (shell.desktop.state.historyAnchor && shell.desktop.state.historyAnchor !== messages.focusedAnchor) {
                messages.focusedAnchor = shell.desktop.state.historyAnchor;
                Qt.callLater(messages.focusTarget);
            } else if (!shell.desktop.state.historyAnchor) {
                messages.focusedAnchor = "";
            }
            if (fileViewer.contextScope && (!shell.desktop.state.unlocked || shell.desktop.state.previewsAllowed === false || fileViewer.contextScope !== shell.draftScope)) {
                fileViewer.clearPreview();
                fileViewer.close();
            }
            shell.selectCurrentChannel();
            shell.restoreDraft();
            const textScope = drafts.reconcile(shell.desktop.state.recordedSubmission, shell.desktop.busy);
            const attachmentScope = drafts.reconcileAttachment(shell.desktop.state.recordedAttachmentSubmission,
                                                              shell.desktop.busy, shell.uploading);
            if (shell.editingScope && (textScope === shell.editingScope || attachmentScope === shell.editingScope)) {
                shell.restoringDraft = true;
                composer.clear();
                shell.restoringDraft = false;
            }
        }
        function onNotificationsRequested() {
            activity.open();
        }
        function onConversationRequested() {
            shell.showSettings = false;
            shell.showAdmin = false;
            memberDrawer.close();
            infoDrawer.close();
        }
    }
    RowLayout {
        anchors.fill: parent
        spacing: 0
        Rectangle {
            visible: !shell.settingsOpen
            Layout.preferredWidth: Theme.serverIconSize + 24
            Layout.fillHeight: true
            color: Theme.rail
            ColumnLayout {
                anchors.fill: parent
                anchors.topMargin: 12
                anchors.bottomMargin: 12
                spacing: 8
                CordsButton {
                    text: "C"
                    Layout.alignment: Qt.AlignHCenter
                    Layout.preferredWidth: Theme.serverIconSize
                    help: "Account settings"
                    onClicked: {
                        shell.showSettings = true;
                        shell.showAdmin = false;
                    }
                }
                ListView {
                    id: serverList
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    spacing: 10
                    clip: true
                    model: shell.desktop.servers
                    delegate: CordsButton {
                        id: serverButton
                        required property var row
                        width: serverList.width
                        height: Theme.serverIconSize
                        padding: 0
                        text: (row.name || row.origin.replace("https://", "")).slice(0, 2).toUpperCase()
                        Accessible.name: (row.name || row.origin) + shell.activityLabel(row.unreadCount, row.mentions)
                        primary: row.selected
                        contentItem: Item {
                            CordsAvatar {
                                objectName: "serverRailIcon"
                                anchors.centerIn: parent
                                width: Theme.serverIconSize
                                height: width
                                name: serverButton.text
                                account: shell.desktop.state.account || ""
                                source: serverButton.row.image || ""
                                shape: serverButton.row.shape || "circle"
                                playing: serverButton.visible && serverButton.y + serverButton.height >= serverList.contentY && serverButton.y <= serverList.contentY + serverList.height
                            }
                        }
                        background: Rectangle {
                            width: Theme.serverIconSize
                            height: width
                            x: (serverButton.width - width) / 2
                            y: (serverButton.height - height) / 2
                            radius: serverButton.row.selected || serverButton.hovered ? 13 : width / 2
                            color: serverButton.row.selected ? Theme.accent : serverButton.hovered ? Theme.hover : Theme.elevated
                            border.width: serverButton.visualFocus ? 2 : 0
                            border.color: Theme.focus
                            Behavior on radius {
                                NumberAnimation {
                                    duration: Theme.reducedMotion ? 0 : 120
                                }
                            }
                        }
                        Rectangle {
                            anchors.left: parent.left
                            anchors.leftMargin: 0
                            anchors.verticalCenter: parent.verticalCenter
                            width: 3
                            height: serverButton.row.selected ? 32 : 16
                            radius: 2
                            visible: serverButton.row.selected || serverButton.hovered
                            color: Theme.text
                        }
                        help: row.origin + (row.archived ? " (archived)" : row.error ? " · " + row.error : row.state === "pending" ? " · Waiting for administrator approval" : row.state === "rejected" ? " · Membership denied" : row.connected ? " · Connected" : " · Not connected")
                        Rectangle {
                            visible: !!serverButton.row.unread
                            width: serverButton.row.mentions ? Math.max(18, serverMentions.implicitWidth + 8) : 9
                            height: serverButton.row.mentions ? 18 : 9
                            radius: height / 2
                            color: Theme.accent
                            anchors.right: parent.right
                            anchors.bottom: parent.bottom
                            CordsLabel {
                                id: serverMentions
                                Accessible.ignored: true
                                anchors.centerIn: parent
                                text: serverButton.row.mentions ? "@" + Math.min(serverButton.row.mentions, 99) : ""
                                color: Theme.textOnAccent
                                font.pixelSize: Theme.captionSize
                                font.bold: true
                            }
                        }
                        enabled: !shell.desktop.busy && !row.archived
                        onClicked: {
                            shell.showSettings = false;
                            shell.showAdmin = false;
                            shell.desktop.selectServer(row.id);
                            if (row.selected && shell.desktop.state.ownership === "UNCLAIMED")
                                serverClaim.open();
                        }
                        TapHandler {
                            acceptedButtons: Qt.RightButton
                            onTapped: serverMenu.popup()
                        }
                        CordsMenu {
                            id: serverMenu
                            CordsMenuItem {
                                text: "Copy server origin"
                                onTriggered: shell.desktop.copy(serverButton.row.origin)
                            }
                            CordsMenuItem {
                                text: "Server settings"
                                onTriggered: {
                                    shell.desktop.selectServer(serverButton.row.id);
                                    shell.showAdmin = true;
                                    shell.showSettings = false;
                                }
                            }
                            CordsMenuItem {
                                text: shell.desktop.state.serverMuted ? "Unmute server notifications" : "Mute server notifications"
                                enabled: serverButton.row.selected && !shell.desktop.busy
                                onTriggered: shell.desktop.muteServer(!shell.desktop.state.serverMuted)
                            }
                            CordsMenuItem {
                                text: "Remove locally…"
                                onTriggered: shell.confirm("Remove server locally", "Remove " + serverButton.row.origin + " from this account's local state. This does not prove remote departure.", function () {
                                    shell.desktop.removeServer(serverButton.row.id, true);
                                })
                            }
                            CordsMenuItem {
                                text: "Verified departure…"
                                onTriggered: shell.confirm("Leave server", "Send a signed departure to " + serverButton.row.origin + " and remove local server state after verification.", function () {
                                    shell.desktop.removeServer(serverButton.row.id, false);
                                })
                            }
                            CordsMenuItem {
                                text: "Archive…"
                                onTriggered: shell.confirm("Archive server", "Leave " + serverButton.row.origin + " and keep a sealed local archive.", function () {
                                    shell.desktop.archiveServer(serverButton.row.id);
                                })
                            }
                        }
                    }
                    ScrollBar.vertical: ScrollBar {}
                }
                CordsIconButton {
                    iconName: "plus"
                    text: "Connect to a Cords server"
                    Layout.alignment: Qt.AlignHCenter
                    Layout.preferredWidth: Theme.serverIconSize
                    help: "Connect to a Cords server"
                    enabled: !shell.desktop.busy
                    onClicked: addServer.open()
                    objectName: "addServerAction"
                }
                CordsIconButton {
                    iconName: "switch"
                    text: "Switch identity"
                    Layout.alignment: Qt.AlignHCenter
                    Layout.preferredWidth: Theme.serverIconSize
                    help: "Switch identity and lock this account (Ctrl+L)"
                    onClicked: shell.desktop.lockAccount(false)
                }
            }
        }
        Rectangle {
            visible: !shell.settingsOpen
            Layout.preferredWidth: shell.width < 850 ? 176 : 240
            Layout.fillHeight: true
            color: Theme.navigation
            ColumnLayout {
                anchors.fill: parent
                anchors.margins: 12
                spacing: 10
                CordsButton {
                    objectName: "directNavigation"
                    readonly property int unread: (shell.desktop.state.directThreads || []).reduce((sum, row) => sum + row.unread, 0)
                    Layout.fillWidth: true
                    visible: !!shell.desktop.state.supportsDirect || !!shell.desktop.state.directThreads?.length
                    readonly property bool needsReview: (shell.desktop.state.directThreads || []).some(row => ["Incoming", "Establish", "Pending"].includes(row.phase))
                    text: "Direct messages" + (unread ? " · " + unread : "") + (needsReview ? " •" : "")
                    Accessible.name: "Direct messages, " + unread + " unread" + (needsReview ? ", review needed" : "")
                    help: needsReview ? "Review requests, secure setup or pending delivery" : "Open direct conversations"
                    onClicked: inbox.launch("")
                }
                CordsButton {
                    id: serverHeader
                    text: (shell.desktop.state.serverProfile || {}).name || (shell.desktop.state.origin ? shell.desktop.state.origin.replace("https://", "") : "Choose a server")
                    quiet: true
                    font.bold: true
                    implicitHeight: 44
                    Layout.fillWidth: true
                    contentItem: RowLayout {
                        CordsLabel {
                            text: serverHeader.text
                            font.bold: true
                            Layout.fillWidth: true
                            elide: Text.ElideRight
                            wrapMode: Text.NoWrap
                        }
                        CordsIcon { name: "chevron" }
                    }
                    help: shell.desktop.state.origin || "Connect using + in the server rail"
                    onClicked: serverHeaderMenu.popup()
                    CordsMenu {
                        id: serverHeaderMenu
                        CordsMenuItem {
                            text: "Synchronize server"
                            enabled: !shell.desktop.busy && !!shell.desktop.state.server
                            onTriggered: shell.desktop.synchronize()
                        }
                        CordsMenuItem {
                            text: "Server settings"
                            enabled: !!shell.desktop.state.server
                            onTriggered: {
                                shell.showAdmin = true;
                                shell.showSettings = false;
                            }
                        }
                        CordsMenuItem {
                            text: shell.admissionAction
                            enabled: !shell.desktop.busy && !!shell.desktop.state.server
                            onTriggered: shell.handleAdmission()
                        }
                        CordsMenuItem {
                            text: shell.desktop.state.serverMuted ? "Unmute server" : "Mute server"
                            enabled: !shell.desktop.busy && !!shell.desktop.state.server
                            onTriggered: shell.desktop.muteServer(!shell.desktop.state.serverMuted)
                        }
                    }
                }
                CordsLabel {
                    text: shell.desktop.state.ownership === "UNCLAIMED" ? "Unclaimed server · owner setup required" : ({
                            pending: "Waiting for administrator approval",
                            rejected: "Membership request denied",
                            active: "Membership approved"
                        })[shell.desktop.state.admission] || "Not authenticated"
                    visible: shell.desktop.state.admission !== "active"
                    color: Theme.secondary
                    font.pixelSize: Theme.captionSize
                }
                CordsButton {
                    objectName: "admissionActionButton"
                    text: shell.admissionAction
                    visible: !!shell.desktop.state.server && !shell.desktop.state.connected
                    Layout.fillWidth: true
                    enabled: !shell.desktop.busy
                    onClicked: shell.handleAdmission()
                }
                RowLayout {
                    Layout.fillWidth: true
                    CordsField {
                        id: filter
                        placeholderText: "Find a channel"
                        Accessible.name: "Find a channel"
                        Accessible.description: "Search all channels, including collapsed categories. Press Down for matches."
                        Keys.onDownPressed: channelList.focusRow(0, 1)
                        Layout.fillWidth: true
                    }
                    CordsButton {
                        text: "⇄"
                        objectName: "openSwitcher"
                        Accessible.name: "Switch channel or server"
                        help: "Switch channel or server (Ctrl+K)"
                        implicitWidth: 34
                        onClicked: finder.begin(true, filter.text)
                    }
                }
                RowLayout {
                    Layout.fillWidth: true
                    CordsLabel {
                        text: "TEXT CHANNELS"
                        font.pixelSize: Theme.captionSize
                        color: Theme.secondary
                        Layout.fillWidth: true
                    }
                    CordsButton {
                        text: "+"
                        implicitWidth: 32
                        visible: !!shell.desktop.state.canCreate
                        enabled: !shell.desktop.busy
                        Accessible.name: "Create channel"
                        help: "Create channel"
                        onClicked: createChannel.open()
                    }
                }
                ListView {
                    id: channelList
                    objectName: "channelNavigation"
                    Accessible.name: "Channels and categories"
                    keyNavigationEnabled: false
                    function focusRow(start, step) {
                        for (let i = start; i >= 0 && i < count; i += step) {
                            const entry = model.get(i);
                            if (filter.text && !(entry.name || "").toLowerCase().includes(filter.text.toLowerCase())) continue;
                            currentIndex = i;
                            positionViewAtIndex(i, ListView.Contain);
                            if (currentItem) currentItem.forceActiveFocus(Qt.TabFocusReason);
                            return;
                        }
                    }
                    function focusRoute() {
                        let i = model.indexOf(shell.route);
                        if (i < 0 && !filter.text) {
                            const parentGroup = (shell.desktop.state.categories || []).find(g => g.routes.includes(shell.route));
                            if (parentGroup) i = model.indexOf("group/" + parentGroup.id);
                        }
                        focusRow(filter.text ? 0 : Math.max(0, i), 1);
                    }
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    model: filter.text || !shell.desktop.state.categories ? shell.desktop.channels : shell.desktop.navigation
                    reuseItems: false
                    clip: true
                    spacing: 4
                    delegate: CordsButton {
                        id: channelButton
                        objectName: row.category ? "categoryHeading" : "channelEntry"
                        required property int index
                        Accessible.description: help + ". Alt+C focuses channels. Use arrow keys to navigate."
                        Accessible.selected: !row.category && row.id === shell.route
                        required property var row
                        width: channelList.width
                        text: row.category ? (row.collapsed ? "▸  " : "▾  ") + row.name : (row.unread ? "● " : "") + (row.favorite ? "★ " : "") + "# " + row.name + (row.retired ? " · archive" : "")
                        font.bold: !!row.category || !!row.unread
                        rightPadding: row.unread ? activityBadge.width + 16 : 8
                        Accessible.name: (row.category ? (row.collapsed ? "Expand " : "Collapse ") : "") + row.name + (row.favorite ? ", favorite" : "") + shell.activityLabel(row.unread, row.mentions)
                        CordsLabel {
                            id: activityBadge
                            anchors.right: parent.right
                            anchors.rightMargin: 8
                            anchors.verticalCenter: parent.verticalCenter
                            color: Theme.accent
                            font.bold: true
                            Accessible.ignored: true
                            function countLabel(value) { return value > 999 ? "999+" : String(value); }
                            text: (channelButton.row.unread ? countLabel(channelButton.row.unread) : "")
                                + (channelButton.row.mentions ? "  @" + countLabel(channelButton.row.mentions) : "")
                        }
                        visible: filter.text.length === 0 || row.name.toLowerCase().includes(filter.text.toLowerCase())
                        height: visible ? Theme.rowHeight : 0
                        quiet: true
                        selected: row.id === shell.route
                        enabled: !shell.desktop.busy
                        help: row.category ? "Show or hide channels on this device" : row.mode === "public" ? "Public: server can read messages" : "End-to-end encrypted"
                        // A persistent tooltip over the previous row hides
                        // the destination of Up. Keep help in the accessible
                        // description and anchor keyboard menus at this row.
                        keyboardTooltip: false
                        function openKeyboardMenu() {
                            if (row.category) return;
                            channelMenu.popup(channelButton, channelButton.width - 8, 0);
                            channelMenu.currentIndex = 0;
                        }
                        Keys.onMenuPressed: openKeyboardMenu()
                        Keys.onPressed: event => {
                            if (!event.modifiers && [Qt.Key_Up, Qt.Key_Down, Qt.Key_Home, Qt.Key_End].includes(event.key)) {
                                const step = event.key === Qt.Key_Up || event.key === Qt.Key_End ? -1 : 1;
                                channelList.focusRow(event.key === Qt.Key_Home ? 0 : event.key === Qt.Key_End ? channelList.count - 1 : index + step, step);
                                event.accepted = true;
                            } else if (!event.modifiers && row.category && (event.key === Qt.Key_Left || event.key === Qt.Key_Right)) {
                                if (!!row.collapsed !== (event.key === Qt.Key_Left)) channelButton.click();
                                event.accepted = true;
                            } else if (event.key === Qt.Key_F10 && (event.modifiers & Qt.ShiftModifier)) {
                                openKeyboardMenu();
                                event.accepted = true;
                            }
                        }
                        onClicked: {
                            if (row.category) {
                                shell.desktop.collapseCategory(row.category, !row.collapsed);
                                return;
                            }
                            shell.showSettings = false;
                            shell.showAdmin = false;
                            shell.desktop.selectChannel(row.id);
                        }
                        TapHandler {
                            acceptedButtons: Qt.RightButton
                            onTapped: if (!channelButton.row.category) channelMenu.popup()
                        }
                        CordsMenu {
                            id: channelMenu
                            objectName: "channelMenu"
                            onClosed: if (channelButton.visible && channelButton.enabled) channelButton.forceActiveFocus(Qt.TabFocusReason)
                            CordsMenuItem {
                                text: "Open channel"
                                enabled: !shell.desktop.busy
                                onTriggered: shell.desktop.selectChannel(channelButton.row.id)
                            }
                            CordsMenuItem {
                                text: channelButton.row.favorite ? "Remove from favorites" : "Add to favorites"
                                enabled: !channelButton.row.category && !shell.desktop.busy && !channelButton.row.retired && (channelButton.row.mode === "public" || !!channelButton.row.joined)
                                onTriggered: shell.desktop.favoriteChannel(channelButton.row.id, !channelButton.row.favorite)
                            }
                            CordsMenuItem {
                                text: shell.desktop.state.routeMuted ? "Unmute conversation" : "Mute conversation"
                                enabled: !shell.desktop.busy && channelButton.row.id === shell.route
                                onTriggered: shell.desktop.muteRoute(channelButton.row.id, !shell.desktop.state.routeMuted)
                            }
                        }
                    }
                    ScrollBar.vertical: ScrollBar {}
                }
                CordsButton {
                    id: sharingButton
                    objectName: "liveSharing"
                    visible: !!shell.desktop.state.supportsActivity && !!shell.desktop.state.server
                    Layout.fillWidth: true
                    text: shell.desktop.state.shareAvailability ? (shell.activityReady ? "Availability shared" : "Availability paused")
                        : shell.desktop.state.shareTyping && !shell.activityReady ? "Typing paused" : "Live activity"
                    help: "Manage availability for this server and typing for the current public channel"
                    onClicked: liveSharing.open()
                }
                CordsButton {
                    text: shell.desktop.state.preferences ? shell.desktop.state.preferences.name : "Your account"
                    selected: true
                    quiet: true
                    implicitHeight: 52
                    contentItem: RowLayout {
                        spacing: 10
                        CordsAvatar {
                            name: shell.desktop.state.preferences ? shell.desktop.state.preferences.name || "Your account" : "Your account"
                            account: shell.desktop.state.account || ""
                            Layout.preferredWidth: 30
                            Layout.preferredHeight: 30
                        }
                        CordsLabel {
                            text: shell.desktop.state.preferences ? shell.desktop.state.preferences.name || "Your account" : "Your account"
                            font.bold: true
                            Layout.fillWidth: true
                            elide: Text.ElideRight
                            wrapMode: Text.NoWrap
                        }
                        CordsIcon {
                            name: "settings"
                        }
                    }
                    Layout.fillWidth: true
                    help: "Account settings"
                    onClicked: {
                        shell.showSettings = true;
                        shell.showAdmin = false;
                    }
                }
            }
        }
        ColumnLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 0
            Rectangle {
                Layout.fillWidth: true
                Layout.preferredHeight: Theme.headerHeight
                color: Theme.conversation
                RowLayout {
                    anchors.fill: parent
                    anchors.margins: 10
                    CordsLabel {
                        text: shell.showSettings ? "Account settings" : shell.showAdmin ? "Server settings" : shell.channel.name ? "# " + shell.channel.name : "Cords"
                        font.bold: true
                        Layout.fillWidth: true
                        elide: Text.ElideRight
                        wrapMode: Text.NoWrap
                    }
                    CordsButton {
                        text: "Pins " + (shell.desktop.state.pinnedIds || []).length
                        objectName: "showPins"
                        visible: !!shell.route && !shell.showSettings && !shell.showAdmin && (shell.desktop.state.pinnedIds || []).length > 0
                        enabled: !shell.desktop.busy
                        onClicked: interaction.begin("Pinned messages", {})
                    }
                    CordsButton {
                        text: "@"
                        implicitWidth: 36
                        Accessible.name: "Mention a member"
                        help: "Mention a member"
                        visible: !!shell.route && !shell.showSettings && !shell.showAdmin && !!shell.desktop.state.supportsInteractions
                        enabled: shell.actionsAllowed && shell.desktop.members.count > 0
                        onClicked: interaction.begin("Mention", {})
                    }
                    CordsField {
                        id: messageSearch
                        objectName: "messageSearch"
                        placeholderText: "Filter page"
                        help: "Filter this page (Ctrl+F). Press Enter to search local history."
                        onAccepted: finder.begin(false, text)
                        onTextChanged: shell.updateMessageMatches()
                        Keys.onEscapePressed: clear()
                        Layout.preferredWidth: shell.width < 850 ? 82 : 130
                        visible: shell.route.length > 0 && !shell.showSettings && !shell.showAdmin
                    }
                    CordsButton {
                        text: "Search"
                        objectName: "openHistorySearch"
                        visible: !!shell.route && !shell.settingsOpen
                        help: "Search local history, authors and pins (Ctrl+Shift+F)"
                        onClicked: finder.begin(false, messageSearch.text)
                    }
                    CordsButton {
                        text: "Activity"
                        visible: !shell.showSettings && !shell.showAdmin && shell.desktop.notifications.count > 0
                        help: "Open pending message notifications"
                        onClicked: activity.open()
                    }
                    CordsIconButton {
                        iconName: "users"
                        text: "Members"
                        quiet: true
                        selected: shell.showMembers
                        visible: !shell.showSettings && !shell.showAdmin
                        help: "Toggle public member directory"
                        onClicked: {
                            if (shell.wide)
                                shell.showMembers = !shell.showMembers;
                            else
                                memberDrawer.open();
                            shell.showInfo = false;
                            if ((shell.showMembers || !shell.wide) && !shell.desktop.busy)
                                shell.desktop.loadDirectory("");
                        }
                    }
                    CordsIconButton {
                        iconName: "info"
                        text: "Info"
                        quiet: true
                        selected: shell.showInfo
                        visible: !shell.showSettings && !shell.showAdmin
                        help: "Conversation security and technical details"
                        onClicked: {
                            if (shell.wide) {
                                shell.showInfo = !shell.showInfo;
                                shell.showMembers = false;
                            } else
                                infoDrawer.open();
                        }
                    }
                    CordsButton {
                        text: "×  Close"
                        quiet: true
                        help: "Return to chat (Escape)"
                        visible: shell.showSettings || shell.showAdmin
                        onClicked: shell.closeSettings()
                    }
                }
            }
            ProgressBar {
                Layout.fillWidth: true
                visible: shell.desktop.busy
                indeterminate: true
                implicitHeight: 3
            }
            CordsLabel {
                text: shell.desktop.state.error === "CORDS_SERVER_UNCLAIMED" ? "This server needs an owner. Choose Claim server to claim it, or ask its operator to finish setup." : shell.desktop.state.error || ""
                color: Theme.danger
                visible: text.length > 0
                Layout.fillWidth: true
                padding: 10
                Accessible.role: Accessible.AlertMessage
            }
            CordsLabel {
                text: shell.desktop.state.notice || ""
                color: Theme.secondary
                visible: text.length > 0 && !["Account unlocked", "Synchronized", "Accepted by server"].includes(text)
                Layout.fillWidth: true
                padding: 8
            }
            SettingsPane {
                id: settingsPane
                onCloseRequested: {
                    shell.showSettings = false;
                    composer.forceActiveFocus();
                }
                visible: shell.showSettings
                desktop: shell.desktop
                Layout.fillWidth: true
                Layout.fillHeight: true
                onProfileRequested: {
                    profile.account = shell.desktop.state.account;
                    profile.open();
                }
            }
            AdminPane {
                id: adminPane
                onCloseRequested: {
                    shell.showAdmin = false;
                    composer.forceActiveFocus();
                }
                visible: shell.showAdmin
                desktop: shell.desktop
                route: shell.route
                Layout.fillWidth: true
                Layout.fillHeight: true
                onProfileRequested: account => shell.openProfile(account)
                onClaimRequested: serverClaim.open()
            }
            RowLayout {
                visible: !shell.showSettings && !shell.showAdmin
                Layout.fillWidth: true
                Layout.fillHeight: true
                spacing: 0
                ColumnLayout {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    spacing: 8
                    Flow {
                        Layout.fillWidth: true
                        Layout.leftMargin: 14
                        Layout.rightMargin: 14
                        visible: !!shell.route && (!!shell.channel.savedPlace || !!shell.channel.firstUnread || !!shell.desktop.state.historyOlder || !!shell.desktop.state.historyBrowsing)
                        spacing: 8
                        CordsButton {
                            objectName: "firstUnread"
                            visible: !!shell.channel.firstUnread
                            enabled: shell.activityAvailable
                            text: "First unread · " + (shell.channel.unread || 0)
                            help: "Jump to the oldest unread post on this device (Ctrl+Shift+U)"
                            onClicked: shell.jumpTo(shell.channel.firstUnread)
                        }
                        CordsButton {
                            objectName: "firstMention"
                            visible: !!shell.channel.firstMention
                            enabled: shell.activityAvailable
                            text: "Mentions · " + (shell.channel.mentions || 0)
                            help: "Jump to your first unread direct mention (Ctrl+Shift+M)"
                            onClicked: shell.jumpTo(shell.channel.firstMention)
                        }
                        CordsButton {
                            objectName: "markChannelRead"
                            visible: !!shell.channel.lastUnread
                            enabled: shell.activityAvailable
                            text: "Mark as read"
                            help: "Clear all current unread posts in this channel on this device, including newer pages"
                            onClicked: shell.desktop.markRead(shell.route, shell.channel.lastUnread)
                        }
                        CordsButton {
                            objectName: "resumeReading"
                            visible: !!shell.channel.savedPlace
                            enabled: !shell.desktop.busy
                            text: "Saved place"
                            help: "Jump to the post you saved on this device"
                            onClicked: shell.jumpTo(shell.channel.savedPlace)
                        }
                        CordsButton {
                            text: "Older messages"
                            objectName: "olderMessages"
                            visible: !!shell.desktop.state.historyOlder
                            enabled: !shell.desktop.busy
                            onClicked: {
                                messages.followTail = false;
                                shell.desktop.olderMessages(shell.route);
                            }
                        }
                        CordsButton {
                            text: "Newer messages"
                            objectName: "newerMessages"
                            visible: !!shell.desktop.state.historyNewer && !shell.channel.retired
                            enabled: !shell.desktop.busy
                            onClicked: {
                                messageSearch.clear();
                                messages.followTail = false;
                                shell.desktop.newerMessages(shell.route);
                            }
                        }
                        CordsButton {
                            text: shell.desktop.state.historyNewer ? "Latest ↓" : "Latest"
                            help: shell.desktop.state.historyNewer ? "Newer posts are available. Return to the latest messages." : "Follow incoming messages"
                            objectName: "latestMessages"
                            visible: !!shell.desktop.state.historyBrowsing
                            enabled: !shell.desktop.busy
                            onClicked: {
                                messages.followTail = true;
                                shell.desktop.latestMessages(shell.route);
                            }
                        }
                    }
                    HistoryView {
                        id: messages
                        objectName: "messageList"
                        property string focusedAnchor: ""
                        function focusTarget() {
                            const index = shell.desktop.messages.indexOf(focusedAnchor);
                            if (index < 0 || !focusedAnchor) return;
                            followTail = false;
                            forceLayout();
                            positionViewAtIndex(index, ListView.Contain);
                            currentIndex = index;
                            if (currentItem) currentItem.forceActiveFocus();
                        }
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        model: shell.desktop.messages
                        clip: true
                        // Pooled TextAreas retain their previous accessible text
                        // after a channel is removed from the authorized list.
                        reuseItems: false
                        spacing: 0
                        leftMargin: 14
                        rightMargin: 14
                        historyScope: [shell.desktop.state.account || "", shell.desktop.state.server || "", shell.route].join("/")
                        browsing: !!shell.desktop.state.historyBrowsing
                        delegate: ItemDelegate {
                            id: message
                            objectName: "messageRow"
                            required property var row
                            required property int index
                            readonly property var previous: index > 0 ? shell.desktop.messages.get(index - 1) : ({})
                            readonly property bool firstUnread: !!shell.channel.firstUnread && row.id === shell.channel.firstUnread
                            readonly property bool grouped: !firstUnread && !messageSearch.text && shell.continuesMessage(previous, row)
                            readonly property bool dayStart: index === 0 || new Date(previous.timestamp * 1000).toDateString() !== new Date(row.timestamp * 1000).toDateString()
                            readonly property var person: shell.desktop.state.people ? shell.desktop.state.people[row.account] || ({}) : ({})
                            width: messages.width - messages.leftMargin - messages.rightMargin
                            visible: !messageSearch.text || row.body.toLowerCase().includes(messageSearch.text.toLowerCase())
                            height: visible ? undefined : 0
                            padding: 8
                            topPadding: grouped ? 2 : 12
                            bottomPadding: 2
                            hoverEnabled: true
                            Accessible.name: (firstUnread ? "First unread. " : "") + "Message from " + row.author + ", " + new Date(row.timestamp * 1000).toLocaleString()
                            Accessible.description: row.body
                            Keys.onMenuPressed: message.openActions()
                            Keys.onPressed: event => {
                                if (event.key === Qt.Key_F10 && (event.modifiers & Qt.ShiftModifier)) {
                                    message.openActions();
                                    event.accepted = true;
                                }
                            }
                            readonly property bool canAct: shell.actionsAllowed && !!row.actionable
                            readonly property bool inView: visible && !shell.showAdmin && !shell.showSettings
                                && y + height >= messages.contentY && y < messages.contentY + messages.height
                            readonly property bool ownMessage: row.account === shell.desktop.state.account
                            HoverHandler {
                                id: messageHover
                            }
                            background: Rectangle {
                                color: messageHover.hovered ? Theme.navigation : "transparent"
                                radius: Theme.radius
                            }
                            contentItem: ColumnLayout {
                                spacing: 8
                                RowLayout {
                                    visible: message.firstUnread && !messageSearch.text
                                    Layout.fillWidth: true
                                    CordsLabel {
                                        text: "New messages"
                                        font.bold: true
                                        color: Theme.accent
                                    }
                                    Rectangle { Layout.fillWidth: true; implicitHeight: 1; color: Theme.accent }
                                }
                                RowLayout {
                                    visible: message.dayStart && !messageSearch.text
                                    Layout.fillWidth: true
                                    spacing: 12
                                    Rectangle { Layout.fillWidth: true; Layout.preferredHeight: 1; color: Theme.divider }
                                    CordsLabel { text: new Date(message.row.timestamp * 1000).toLocaleDateString(Qt.locale(), Locale.LongFormat); color: Theme.muted; font.pixelSize: Theme.captionSize }
                                    Rectangle { Layout.fillWidth: true; Layout.preferredHeight: 1; color: Theme.divider }
                                }
                                RowLayout {
                                    Layout.fillWidth: true
                                    spacing: 12
                                    Item {
                                        Layout.preferredWidth: 40
                                        Layout.preferredHeight: message.grouped ? Theme.bodySize + 6 : 40
                                        Layout.alignment: Qt.AlignTop
                                        CordsButton {
                                            id: messageAvatarButton
                                            anchors.fill: parent
                                            visible: !message.grouped
                                            padding: 0
                                            quiet: true
                                            text: message.row.author || "Verified sender"
                                            help: "Open account profile"
                                            enabled: !!message.row.account
                                            onClicked: shell.openProfile(message.row.account, messageAvatarButton)
                                            contentItem: CordsAvatar {
                                                name: message.row.author
                                                account: message.row.account
                                                source: message.person.image || ""
                                                shape: message.person.shape || "circle"
                                                playing: messageHover.hovered && message.visible && !message.grouped && message.y + message.height >= messages.contentY && message.y <= messages.contentY + messages.height
                                            }
                                        }
                                        CordsLabel {
                                            anchors.centerIn: parent
                                            visible: message.grouped && (messageHover.hovered || message.visualFocus)
                                            text: new Date(message.row.timestamp * 1000).toLocaleTimeString(Qt.locale(), Locale.ShortFormat)
                                            color: Theme.muted
                                            font.pixelSize: Theme.captionSize
                                        }
                                    }
                                    ColumnLayout {
                                        Layout.fillWidth: true
                                        spacing: 2
                                        RowLayout {
                                            visible: !message.grouped
                                            CordsButton {
                                                id: messageAuthorButton
                                                text: message.row.author || "Verified sender"
                                                quiet: true
                                                font.bold: true
                                                padding: 0
                                                implicitHeight: Theme.bodySize + 8
                                                Layout.maximumWidth: Math.max(90, message.width * 0.45)
                                                enabled: !!message.row.account
                                                onClicked: shell.openProfile(message.row.account, messageAuthorButton)
                                            }
                                            CordsLabel {
                                                text: new Date(message.row.timestamp * 1000).toLocaleTimeString(Qt.locale(), Locale.ShortFormat)
                                                font.pixelSize: Theme.captionSize
                                                color: Theme.muted
                                                Layout.fillWidth: true
                                                Layout.minimumWidth: 0
                                                wrapMode: Text.NoWrap
                                                elide: Text.ElideRight
                                            }
                                        }
                                        Loader {
                                            active: !!message.row.reply
                                            visible: active
                                            Layout.fillWidth: true
                                            sourceComponent: CordsButton {
                                                quiet: true
                                                text: message.row.reply ? "↳ " + shell.previewTitle(message.row.reply) : ""
                                                help: "Go to original message in local history"
                                                enabled: !shell.desktop.busy
                                                onClicked: shell.jumpTo(message.row.reply)
                                            }
                                        }
                                        Loader {
                                            active: !!message.row.mention
                                            visible: active
                                            Layout.maximumWidth: parent.width
                                            sourceComponent: CordsButton {
                                                text: "@" + (message.row.mentionName || "")
                                                help: message.row.mention || ""
                                                quiet: true
                                                onClicked: shell.openProfile(message.row.mention, this)
                                            }
                                        }
                                        CordsLabel {
                                            visible: !!message.row.pinned || !!message.row.edited || messages.focusedAnchor === message.row.id
                                            color: Theme.secondary
                                            text: [message.row.pinned ? "Pinned" : "", message.row.edited ? "Edited" : "",
                                                messages.focusedAnchor === message.row.id ? "Selected message" : ""].filter(s => !!s).join(" · ")
                                        }
                                        TextArea {
                                            objectName: "messageText"
                                            text: message.row.body
                                            textFormat: TextEdit.PlainText
                                            readOnly: true
                                            selectByMouse: true
                                            wrapMode: TextEdit.Wrap
                                            color: Theme.text
                                            font.pixelSize: Theme.bodySize
                                            padding: 0
                                            Layout.fillWidth: true
                                            background: null
                                            Accessible.name: "Message from " + message.row.author + ", " + new Date(message.row.timestamp * 1000).toLocaleString()
                                            Accessible.description: message.row.body
                                            // TextArea consumes secondary clicks before the row
                                            // handler. Leave primary selection and copy intact.
                                            MouseArea {
                                                anchors.fill: parent
                                                acceptedButtons: Qt.RightButton
                                                onClicked: message.openActions()
                                            }
                                        }
                                        Flow {
                                            visible: (message.row.reactions || []).length > 0
                                            Layout.fillWidth: true
                                            spacing: 4
                                            Repeater {
                                                model: message.row.reactions || []
                                                delegate: CordsButton {
                                                    required property var modelData
                                                    text: modelData.emoji + " " + modelData.count
                                                    primary: !!modelData.mine
                                                    enabled: message.canAct
                                                    Accessible.name: (modelData.mine ? "Remove your reaction " : "React ") + text
                                                    onClicked: shell.desktop.react(shell.route, message.row.id, modelData.emoji, !modelData.mine)
                                                }
                                            }
                                        }
                                        Loader {
                                            Layout.fillWidth: true
                                            Layout.maximumWidth: 480
                                            active: !!message.row.link && !!message.row.actionable && !!shell.desktop.state.preferences?.linkPreviews
                                            visible: active
                                            sourceComponent: MessagePreview {
                                                desktop: shell.desktop
                                                route: shell.route
                                                messageId: message.row.id
                                                website: message.row.link || ""
                                                inView: message.inView
                                            }
                                        }
                                        Repeater {
                                            model: message.row.attachments || []
                                            delegate: ColumnLayout {
                                                id: fileActions
                                                required property var modelData
                                                Layout.fillWidth: true
                                                readonly property bool videoHint: /\.(mp4|m4v|mov)$/i.test(modelData.name) || modelData.media === "video/mp4"
                                                readonly property bool audioHint: /\.wav$/i.test(modelData.name) || modelData.media === "audio/wav"
                                                readonly property bool playable: videoHint || audioHint
                                                readonly property bool canOpen: !playable && Number(modelData.size) > 0
                                                    && Number(modelData.size) <= 8388608
                                                readonly property bool imageHint: /\.(png|jpg|jpeg|gif|webp|jxl|avif|bmp)$/i.test(modelData.name)
                                                    || String(modelData.media || "").startsWith("image/")
                                                Loader {
                                                    Layout.fillWidth: true
                                                    Layout.maximumWidth: 480
                                                    visible: active
                                                    active: !!message.row.actionable && (fileActions.imageHint || fileActions.playable)
                                                        && fileActions.modelData.size > 0
                                                        && fileActions.modelData.size <= (fileActions.playable ? 104857600 : 8388608)
                                                    sourceComponent: MessagePreview {
                                                        desktop: shell.desktop
                                                        route: shell.route
                                                        messageId: message.row.id
                                                        objectId: fileActions.modelData.id
                                                        fileName: fileActions.modelData.name
                                                        videoHint: fileActions.videoHint
                                                        audioHint: fileActions.audioHint
                                                        byteCount: Number(fileActions.modelData.size)
                                                        inView: message.inView
                                                        onExpand: if (!shell.desktop.busy) shell.desktop.openAttachment(route, messageId, objectId)
                                                    }
                                                }
                                                RowLayout {
                                                    Layout.fillWidth: true
                                                    CordsLabel {
                                                        visible: !fileActions.canOpen
                                                        Layout.fillWidth: true
                                                        text: fileActions.modelData.name + " · " + Number(fileActions.modelData.size).toLocaleString(Qt.locale(), "f", 0) + " bytes"
                                                            + (fileActions.playable || fileActions.imageHint ? "" : " · Save to view")
                                                        elide: Text.ElideMiddle
                                                        maximumLineCount: 1
                                                    }
                                                    enabled: !shell.desktop.busy && !!shell.desktop.state.connected
                                                        && !shell.desktop.state.transferId
                                                    CordsButton {
                                                        Layout.fillWidth: true
                                                        visible: fileActions.canOpen
                                                        text: "Preview " + fileActions.modelData.name
                                                        help: (fileActions.modelData.media || "File") + " · " + Number(fileActions.modelData.size || 0).toLocaleString(Qt.locale(), "f", 0) + " bytes · Verified image or plain-text preview up to 8 MiB"
                                                        onClicked: shell.desktop.openAttachment(shell.route, message.row.id, fileActions.modelData.id)
                                                    }
                                                    CordsButton {
                                                        text: "Save"
                                                        Accessible.name: "Save " + fileActions.modelData.name
                                                        onClicked: {
                                                            saveAttachmentFile.contextScope = shell.draftScope;
                                                            saveAttachmentFile.messageId = message.row.id;
                                                            saveAttachmentFile.attachmentId = fileActions.modelData.id;
                                                            saveAttachmentFile.open();
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                        CordsLabel {
                                            text: message.row.transmission || ""
                                            visible: text.length > 0
                                            font.pixelSize: Theme.captionSize
                                            color: text === "Send failed" ? Theme.danger : Theme.muted
                                            Layout.fillWidth: true
                                        }
                                    }
                                }
                            }
                            TapHandler {
                                acceptedButtons: Qt.RightButton
                                onTapped: message.openActions()
                            }
                            CordsIconButton {
                                iconName: "more"
                                text: "Message actions"
                                visible: messageHover.hovered || message.visualFocus || !!message.actionsMenu?.opened
                                anchors.right: parent.right
                                anchors.top: parent.top
                                anchors.topMargin: message.dayStart ? 28 : 0
                                implicitWidth: 32
                                implicitHeight: 32
                                onClicked: message.openActions()
                            }
                            // Allocate actions only for messages whose menu is opened.
                            property var actionsMenu: null
                            function openActions() {
                                if (!actionsMenu) actionsMenu = menuTemplate.createObject(message);
                                if (actionsMenu) actionsMenu.popup();
                            }
                            Component {
                                id: menuTemplate
                                CordsMenu {
                                    objectName: "messageContextMenu"
                                    CordsMenuItem {
                                        text: "Reply…"
                                        available: message.canAct
                                        onTriggered: interaction.begin("Reply", message.row)
                                    }
                                    CordsMenuItem {
                                        text: "React…"
                                        available: message.canAct
                                        onTriggered: interaction.begin("React", message.row)
                                    }
                                    CordsMenuItem {
                                        text: message.row.pinned ? "Unpin" : "Pin for channel"
                                        available: message.canAct
                                        onTriggered: shell.desktop.pinMessage(shell.route, message.row.id, !message.row.pinned)
                                    }
                                    CordsMenuItem {
                                        readonly property bool saved: shell.channel.savedPlace === message.row.id
                                        text: saved ? "Clear saved place" : "Save my place here"
                                        available: !shell.desktop.busy && !!message.row.actionable && !message.row.deleted
                                            && !shell.channel.retired && shell.channel.id === shell.route
                                        onTriggered: shell.desktop.savePlace(shell.route, saved ? "" : message.row.id)
                                    }
                                    CordsMenuItem {
                                        text: "Edit…"
                                        available: message.canAct && message.ownMessage
                                        onTriggered: interaction.begin("Edit", message.row)
                                    }
                                    CordsMenuItem {
                                        text: "Delete…"
                                        available: message.canAct && message.ownMessage
                                        onTriggered: interaction.begin("Delete", message.row)
                                    }
                                    CordsMenuItem {
                                        text: "Copy message"
                                        onTriggered: shell.desktop.copy(message.row.body)
                                    }
                                    CordsMenuItem {
                                        text: "Copy message ID"
                                        onTriggered: shell.desktop.copy(message.row.id)
                                    }
                                }
                            }
                        }
                        ScrollBar.vertical: ScrollBar {
                            onPressedChanged: messages.followTail = !pressed && messages.atYEnd && !messages.browsing
                        }
                        CordsEmptyState {
                            readonly property bool historyLoaded: !!shell.desktop.state.historyLoaded && shell.desktop.state.connected && !shell.desktop.state.error
                            readonly property bool loadingHistory: !!shell.route && !historyLoaded && shell.desktop.busy
                            anchors.centerIn: parent
                            objectName: "conversationEmptyState"
                            width: Math.min(440, parent.width - 48)
                            visible: messages.count === 0 || !!messageSearch.text && shell.matchingMessages === 0
                            title: messageSearch.text ? "No loaded messages match" : shell.desktop.state.admission === "pending" ? "Waiting for administrator approval" : shell.desktop.state.admission === "rejected" ? "Your request to join was denied" : !shell.route ? "Choose a conversation" : loadingHistory ? "Loading messages…" : historyLoaded ? (shell.channel.mode === "encrypted" ? "No messages available yet" : "No messages yet") : "Messages haven't been loaded on this device"
                            explanation: messageSearch.text ? "Search covers only the message bodies currently loaded in this conversation. Load older history to expand its scope." : shell.desktop.state.admission === "pending" ? "Your request to join " + shell.desktop.state.origin + " has been submitted. An administrator must approve it before you can access this server." : shell.desktop.state.admission === "rejected" ? "An administrator declined your request to join " + shell.desktop.state.origin + ". You can submit a new request." : !shell.route ? "Select a server and channel from the sidebar." : loadingHistory ? "Fetching the messages available to this device." : historyLoaded ? (shell.channel.mode === "encrypted" ? "You're up to date with the history available to this device. Messages from before this device was added may be unavailable." : "You're up to date. New messages will appear here.") : "This device has no locally available messages for this channel. Load messages when connected; an empty cache does not mean the conversation is empty."
                            actionText: messageSearch.text ? "Clear search" : ["pending", "rejected"].includes(shell.desktop.state.admission) ? (shell.desktop.state.admission === "pending" ? "Check approval status" : "Submit a new request") : shell.route && shell.desktop.state.connected && !historyLoaded && !loadingHistory ? "Load messages" : ""
                            busy: !messageSearch.text && shell.desktop.busy
                            onActionRequested: {
                                if (messageSearch.text)
                                    messageSearch.clear();
                                else if (["pending", "rejected"].includes(shell.desktop.state.admission))
                                    shell.desktop.authenticate();
                                else
                                    shell.desktop.synchronize();
                            }
                        }
                    }
                    CordsLabel {
                        visible: shell.channel.mode === "public"
                        text: "Public channel · this server can read messages"
                        color: Theme.warning
                        Layout.fillWidth: true
                        Layout.leftMargin: 16
                    }
                    CordsButton {
                        text: "Acknowledge public successor"
                        visible: !!shell.channel.acknowledgement
                        enabled: !shell.desktop.busy
                        onClicked: shell.confirm("Public successor", "This is a different channel identity. Its messages are readable by the server. Continue only if you accept this change.", function () {
                            shell.desktop.acknowledgePublic(shell.route);
                        })
                    }
                    RowLayout {
                        visible: !!shell.desktop.state.transferId
                        Layout.fillWidth: true
                        Layout.leftMargin: 16
                        Layout.rightMargin: 16
                        CordsLabel {
                            objectName: "attachmentProgress"
                            readonly property var transfer: shell.desktop.state
                            text: (transfer.transferKind || "") +
                                (transfer.transferFiles > 1 ? " · " + transfer.transferFile + " of " + transfer.transferFiles : "") +
                                (transfer.transferTotal > 0 ? " · " + Math.floor(100 * transfer.transferDone / transfer.transferTotal) + "%" : "")
                            Layout.fillWidth: true
                            Accessible.role: Accessible.ProgressBar
                        }
                        CordsButton {
                            objectName: "cancelAttachmentTransfer"
                            text: "Cancel transfer"
                            onClicked: shell.desktop.cancelTransfer(shell.desktop.state.transferId)
                        }
                    }
                    Repeater {
                        model: shell.attachmentDrafts
                        delegate: RowLayout {
                            id: attachmentDraft
                            required property var modelData
                            Layout.fillWidth: true
                            Layout.leftMargin: 16
                            Layout.rightMargin: 16
                            CordsLabel {
                                text: attachmentDraft.modelData.name
                                textFormat: Text.PlainText
                                elide: Text.ElideRight
                                Layout.fillWidth: true
                            }
                            CordsButton {
                                objectName: "removeAttachment"
                                text: "Remove"
                                help: "Remove " + attachmentDraft.modelData.name + " from this draft"
                                enabled: !shell.desktop.busy && !shell.uploadingThisDraft
                                onClicked: shell.desktop.removeAttachment(shell.route, attachmentDraft.modelData.id)
                            }
                        }
                    }
                    Rectangle {
                        objectName: "composerSurface"
                        Layout.fillWidth: true
                        Layout.leftMargin: 16
                        Layout.rightMargin: 16
                        Layout.preferredHeight: Math.min(160, Math.max(52, composer.contentHeight + 24))
                        color: Theme.input
                        radius: Theme.popoverRadius
                        border.width: composer.activeFocus ? 2 : 1
                        border.color: composer.activeFocus || attachmentDrop.containsDrag ? Theme.focus : Theme.divider
                        DropArea {
                            id: attachmentDrop
                            objectName: "attachmentDrop"
                            anchors.fill: parent
                            z: 1
                            enabled: attachFiles.visible && attachFiles.enabled && !shell.settingsOpen
                            property string scope: ""
                            function eligible(event) {
                                return event.hasUrls && (event.supportedActions & Qt.CopyAction) !== 0
                                    && shell.desktop.canDropAttachments(event.urls, 8 - shell.attachmentDrafts.length);
                            }
                            onEntered: drag => {
                                drag.accepted = eligible(drag);
                                scope = drag.accepted ? shell.draftScope : "";
                            }
                            onExited: scope = ""
                            onDropped: drop => {
                                const valid = enabled && scope === shell.draftScope && eligible(drop);
                                scope = "";
                                if (!valid) {
                                    drop.accepted = false;
                                    return;
                                }
                                // Staging never transfers ownership of the source file.
                                drop.accept(Qt.CopyAction);
                                shell.desktop.stageAttachments(shell.route, drop.urls);
                            }
                        }
                        RowLayout {
                            anchors.fill: parent
                            anchors.margins: 6
                            spacing: 4
                            CordsButton {
                                id: attachFiles
                                objectName: "chooseAttachments"
                                text: "Attach files"
                                visible: !!shell.desktop.state.supportsAttachments && !!shell.route
                                enabled: composer.enabled && !!shell.desktop.state.connected && !shell.desktop.busy && shell.attachmentDrafts.length < 8
                                onClicked: {
                                    chooseAttachmentFiles.contextScope = shell.draftScope;
                                    chooseAttachmentFiles.open();
                                }
                            }
                            ScrollView {
                                Layout.fillWidth: true
                                Layout.fillHeight: true
                                contentWidth: availableWidth
                                clip: true
                                TextArea {
                                    id: composer
                                    objectName: "messageComposer"
                                    placeholderText: shell.route ? "Message #" + (shell.channel.name || "channel") : "Choose a channel"
                                    textFormat: TextEdit.PlainText
                                    color: Theme.text
                                    placeholderTextColor: Theme.muted
                                    wrapMode: TextEdit.Wrap
                                    selectByMouse: true
                                    inputMethodHints: Qt.ImhNoPredictiveText | Qt.ImhSensitiveData
                                    enabled: !shell.composerRestriction
                                    font.pixelSize: Theme.bodySize
                                    padding: 10
                                    background: null
                                    Accessible.name: "Message composer"
                                    Accessible.description: shell.composerRestriction || "Enter to send. Shift+Enter for a new line."
                                    onTextEdited: if (!shell.restoringDraft && activeFocus)
                                        shell.desktop.typingInput(shell.route, text.length > 0)
                                    onTextChanged: {
                                        if (!shell.restoringDraft && shell.route && shell.desktop.state.unlocked) {
                                            const revision = shell.desktop.editComposerDraft(shell.route, text);
                                            drafts.edit(shell.editingScope, text, revision);
                                        }
                                    }
                                    Keys.onPressed: event => {
                                        if (event.matches(StandardKey.Paste) && shell.desktop.pasteImage(shell.route))
                                            event.accepted = true;
                                    }
                                    Keys.onReturnPressed: event => {
                                        if (!(event.modifiers & Qt.ShiftModifier)) {
                                            send.clicked();
                                            event.accepted = true;
                                        } else
                                            event.accepted = false;
                                    }
                                }
                            }
                            CordsIconButton {
                                id: send
                                objectName: "sendMessage"
                                iconName: "send"
                                text: "Send message"
                                quiet: true
                                Layout.alignment: Qt.AlignBottom
                                enabled: composer.enabled && !!shell.desktop.state.connected && !shell.desktop.busy &&
                                    (shell.attachmentDrafts.length > 0 ? !shell.desktop.state.transferId : composer.text.trim().length > 0)
                                help: shell.composerRestriction || (!shell.desktop.state.connected ? "Reconnect to send this draft" : "Send message (Enter)")
                                onClicked: {
                                    if (!enabled)
                                        return;
                                    shell.desktop.typingInput(shell.route, false);
                                    if (shell.attachmentDrafts.length) {
                                        drafts.beginAttachment(shell.editingScope, shell.desktop.state.recordedAttachmentSubmission);
                                        shell.desktop.sendComposerDraft(shell.route, composer.text,
                                            shell.attachmentDrafts.map(file => file.id), drafts.vaultRevisionFor(shell.editingScope));
                                    } else {
                                        drafts.begin(shell.editingScope, shell.desktop.state.recordedSubmission);
                                        shell.desktop.sendComposerDraft(shell.route, composer.text, [], drafts.vaultRevisionFor(shell.editingScope));
                                    }
                                }
                            }
                        }
                    }
                    CordsLabel {
                        objectName: "typingIndicator"
                        readonly property var accounts: shell.desktop.liveActivity.typing || []
                        visible: accounts.length > 0 && !!shell.desktop.state.shareTyping
                        text: accounts.length === 1 ? (shell.desktop.state.people?.[accounts[0]]?.name || "Someone") + " is typing…"
                            : accounts.length + " people are typing…"
                        font.pixelSize: Theme.captionSize
                        color: Theme.accent
                        Accessible.role: Accessible.StaticText
                        Accessible.name: text
                        Layout.fillWidth: true
                    }
                    CordsLabel {
                        objectName: "composerFeedback"
                        text: attachmentDrop.containsDrag ? "Drop files to attach to this draft" : shell.composerRestriction || (shell.route && !shell.desktop.state.connected ? "Offline. Reconnect to send your draft." : "Enter to send · Shift+Enter for a new line")
                        color: Theme.muted
                        font.pixelSize: Theme.captionSize
                        Layout.fillWidth: true
                        Layout.leftMargin: 16
                        Layout.rightMargin: 16
                        Layout.bottomMargin: 12
                    }
                }
                MemberList {
                    id: memberRail
                    visible: shell.showMembers && shell.wide
                    desktop: shell.desktop
                    Layout.preferredWidth: 240
                    Layout.fillHeight: true
                    onProfileRequested: (account, anchor) => shell.openProfile(account, anchor)
                }
                ConversationInfo {
                    visible: shell.showInfo && shell.wide
                    desktop: shell.desktop
                    channel: shell.channel
                    route: shell.route
                    Layout.preferredWidth: 240
                    Layout.fillHeight: true
                }
            }
        }
    }
    Drawer {
        id: infoDrawer
        edge: Qt.RightEdge
        width: Math.min(300, shell.width - 40)
        height: shell.height
        ConversationInfo {
            anchors.fill: parent
            desktop: shell.desktop
            channel: shell.channel
            route: shell.route
        }
    }
    Drawer {
        id: memberDrawer
        edge: Qt.RightEdge
        width: Math.min(300, shell.width - 40)
        height: shell.height
        MemberList {
            id: drawerMembers
            anchors.fill: parent
            desktop: shell.desktop
            onProfileRequested: (account, anchor) => shell.openProfile(account, anchor)
        }
    }
    CordsDialog {
        id: fileViewer
        objectName: "attachmentViewer"
        property string contextScope: ""
        property bool actualSize: false
        title: "Verified attachment"
        width: Math.min(760, shell.width - 32)
        function clearPreview() {
            contextScope = "";
            actualSize = false;
            fileImage.source = "";
            fileText.text = "";
        }
        onClosed: clearPreview()
        ColumnLayout {
            width: parent.width
            spacing: 12
            RowLayout {
                visible: imageViewport.visible
                CordsLabel {
                    Layout.fillWidth: true
                    text: "First frame · " + fileImage.sourceSize.width + " × " + fileImage.sourceSize.height + " px preview"
                }
                CordsButton {
                    text: fileViewer.actualSize ? "Fit to window" : "Actual preview size"
                    onClicked: fileViewer.actualSize = !fileViewer.actualSize
                }
            }
            Flickable {
                id: imageViewport
                Layout.fillWidth: true
                Layout.preferredHeight: Math.min(480, shell.height * 0.55)
                visible: fileImage.source.toString().length > 0
                clip: true
                boundsBehavior: Flickable.StopAtBounds
                contentWidth: fileViewer.actualSize ? Math.max(width, fileImage.sourceSize.width) : width
                contentHeight: fileViewer.actualSize ? Math.max(height, fileImage.sourceSize.height) : height
                ScrollBar.horizontal: ScrollBar {}
                ScrollBar.vertical: ScrollBar {}
                Image {
                    id: fileImage
                    anchors.centerIn: parent
                    width: fileViewer.actualSize ? sourceSize.width : imageViewport.width
                    height: fileViewer.actualSize ? sourceSize.height : imageViewport.height
                    cache: false
                    fillMode: Image.PreserveAspectFit
                    Accessible.name: "Verified image, first frame"
                }
            }
            ScrollView {
                Layout.fillWidth: true
                Layout.preferredHeight: Math.min(480, shell.height * 0.55)
                visible: fileText.text.length > 0
                clip: true
                TextArea {
                    id: fileText
                    objectName: "attachmentPlainText"
                    readOnly: true
                    textFormat: TextEdit.PlainText
                    selectByMouse: true
                    wrapMode: TextEdit.Wrap
                    color: Theme.text
                    background: null
                    Accessible.name: "Verified attachment text"
                }
            }
            CordsButton {
                text: "Close"
                Layout.alignment: Qt.AlignRight
                onClicked: fileViewer.close()
            }
        }
    }
    CordsDialog {
        id: addServer
        objectName: "addServerDialog"
        title: "Add Server"
        ColumnLayout {
            width: parent.width
            spacing: 12
            CordsButton {
                objectName: "createServerAction"
                Layout.fillWidth: true
                text: "Create a Server"
                onClicked: {
                    addServer.close();
                    createServer.open();
                }
            }
            CordsButton {
                objectName: "joinServerAction"
                Layout.fillWidth: true
                text: "Join a Server"
                onClicked: {
                    addServer.close();
                    joinServer.open();
                }
            }
            CordsButton { text: "Cancel"; onClicked: addServer.close() }
        }
    }
    CordsDialog {
        id: createServer
        objectName: "createServerDialog"
        title: "Create a Server"
        property url keyFile: ""
        property bool requested: false
        property bool reviewRequested: false
        property bool cancelRequested: false
        property string recoveryId: ""
        property bool authenticateRecovery: false
        readonly property var recoveryRows: shell.desktop.state.deploymentRecovery || []
        readonly property var recovery: recoveryRows.find(record => record.id === recoveryId) || null
        readonly property var preflight: shell.desktop.state.deployment || ({})
        readonly property bool hasResult: requested && !shell.desktop.busy
        readonly property bool reviewing: reviewRequested && (!!preflight.planId || !!preflight.finished)
        closePolicy: shell.desktop.busy ? Popup.NoAutoClose : Popup.CloseOnEscape
        onAboutToShow: {
            if (preflight.backendReady && !preflight.finished) {
                reviewRequested = true;
                return;
            }
            requested = false;
            reviewRequested = false;
            cancelRequested = false;
            recoveryId = "";
            authenticateRecovery = false;
            nginxBackend.clear();
            dockerMethod.checked = true;
            showDeploymentAdvanced.checked = false;
            deploymentRouting.currentIndex = 0;
            backendHttpsPort.text = "4848";
            certificateNames.clear();
            certificateOrganization.clear();
            certificateMode.currentIndex = 0;
            certificateChain.file = "";
            certificateKey.file = "";
            certificateCa.file = "";
            certificateUpstream.clear();
        }
        function selectRecovery(record) {
            reviewRequested = false;
            authenticateRecovery = false;
            requested = false;
            recoveryId = record.id;
            sshHost.text = record.host;
            sshPort.text = String(record.port);
            sshUser.text = record.user;
            deploymentOrigin.text = record.origin;
            backendHttpsPort.text = String(record.backendPort);
            deploymentRouting.currentIndex = record.routingMode;
            certificateMode.currentIndex = record.administratorCertificate ? 1 : 0;
            certificateUpstream.text = record.upstreamName;
            nginxBackend.text = record.proxyAddress;
        }
        onClosed: {
            sshSecret.clear();
            installSudoPassword.clear();
            recoverySudo.clear();
            if (!shell.desktop.busy && (!preflight.backendReady || preflight.finished))
                shell.desktop.closeDeploymentPreflight();
        }
        FileDialog {
            id: chooseSshKey
            title: "Choose an SSH private key"
            fileMode: FileDialog.OpenFile
            onAccepted: {
                if (createServer.opened) {
                    createServer.keyFile = selectedFile;
                    createServer.requested = false;
                }
            }
        }
        component DeploymentCertificateFile: ColumnLayout {
            id: selection
            required property string label
            property url file: ""
            FileDialog {
                id: picker
                title: selection.label
                fileMode: FileDialog.OpenFile
                onAccepted: selection.file = selectedFile
            }
            RowLayout {
                Layout.fillWidth: true
                CordsButton {
                    Layout.fillWidth: true
                    text: selection.label
                    onClicked: picker.open()
                    DropArea {
                        anchors.fill: parent
                        property url enteredFile: ""

                        function oneFile(urls) {
                            return urls.length === 1 && urls[0].toString().startsWith("file:")
                                ? urls[0] : "";
                        }

                        onEntered: drag => {
                            enteredFile = oneFile(drag.urls);
                            drag.accepted = enteredFile.toString().length > 0;
                        }
                        onExited: enteredFile = ""
                        onDropped: drop => {
                            const urls = drop.urls;
                            // Some native sources expose the URLs only during drag entry.
                            const file = drop.hasUrls && urls.length === 0
                                ? enteredFile : oneFile(urls);
                            enteredFile = "";
                            if (file.toString().length > 0) {
                                selection.file = file;
                                drop.acceptProposedAction();
                            }
                        }
                    }
                }
                CordsButton {
                    visible: selection.file.toString().length > 0
                    text: "Clear"
                    onClicked: selection.file = ""
                }
            }
            CordsLabel {
                Layout.fillWidth: true
                visible: selection.file.toString().length > 0
                text: selection.file.toString()
                textFormat: Text.PlainText
            }
        }
        contentItem: ScrollView {
            id: createScroll
            clip: true
            contentWidth: availableWidth
            implicitHeight: Math.min(createForm.implicitHeight, 530)
            ColumnLayout {
                id: createForm
                width: createScroll.availableWidth
                spacing: 10
                Repeater {
                    model: createServer.reviewing || createServer.recovery ? [] : createServer.recoveryRows
                    delegate: CordsButton {
                        required property var modelData
                        objectName: "savedDeploymentChoice"
                        text: "Resume deployment · " + modelData.origin
                        enabled: !shell.desktop.busy
                        onClicked: createServer.selectRecovery(modelData)
                    }
                }
                ColumnLayout {
                    Layout.fillWidth: true
                    visible: !!createServer.recovery && !createServer.reviewing
                    CordsLabel {
                        Layout.fillWidth: true
                        textFormat: Text.PlainText
                        text: createServer.recovery
                            ? createServer.recovery.method + " · " + createServer.recovery.origin + "\n"
                              + createServer.recovery.user + "@" + createServer.recovery.host + ":" + createServer.recovery.port
                            : ""
                    }
                    CordsLabel {
                        Layout.fillWidth: true
                        text: "The backend was ready when saved. Verify that it is ready now and finish owner enrollment."
                    }
                    CordsLabel {
                        Layout.fillWidth: true
                        visible: shell.desktop.busy && !!text
                        text: createServer.preflight.stage || ""
                    }
                    CordsLabel {
                        Layout.fillWidth: true
                        visible: !!text && !shell.desktop.busy && !createServer.hasResult
                        textFormat: Text.PlainText
                        text: shell.desktop.state.error || ""
                    }
                    CordsField {
                        id: recoverySudo
                        Layout.fillWidth: true
                        visible: createServer.hasResult && !!createServer.preflight.architecture
                                 && !createServer.preflight.root && !createServer.preflight.passwordlessSudo
                        placeholderText: "Sudo password if needed to read service logs"
                        echoMode: TextInput.Password
                        inputMethodHints: Qt.ImhSensitiveData | Qt.ImhNoPredictiveText
                    }
                    CordsButton {
                        objectName: "resumeSavedDeployment"
                        text: "Verify endpoint and resume"
                        primary: true
                        enabled: !shell.desktop.busy
                        onClicked: {
                            createServer.reviewRequested = true;
                            shell.desktop.resumeDeployment(createServer.recoveryId, recoverySudo.text);
                            recoverySudo.clear();
                        }
                    }
                    CordsButton {
                        visible: !createServer.authenticateRecovery
                        text: "Authenticate to the saved SSH host"
                        enabled: !shell.desktop.busy
                        onClicked: createServer.authenticateRecovery = true
                    }
                    CordsButton {
                        visible: deploymentRouting.currentIndex !== 0
                        text: "Nginx configuration example"
                        enabled: !shell.desktop.busy
                        onClicked: nginxHelper.open()
                    }
                    CordsButton {
                        text: "Dismiss local record"
                        enabled: !shell.desktop.busy
                        onClicked: dismissRecovery.open()
                    }
                    CordsButton {
                        text: "Back"
                        enabled: !shell.desktop.busy
                        onClicked: {
                            createServer.recoveryId = "";
                            createServer.authenticateRecovery = false;
                            createServer.requested = false;
                        }
                    }
                }
                ColumnLayout {
                    Layout.fillWidth: true
                    visible: !createServer.reviewing && (!createServer.recovery || createServer.authenticateRecovery)
                CordsField {
                    id: serverDisplayName
                    Layout.fillWidth: true
                    placeholderText: "Server display name"
                    visible: !createServer.recovery
                }
                CordsField {
                    id: sshHost
                    Layout.fillWidth: true
                    placeholderText: "SSH hostname or IP address"
                    readOnly: !!createServer.recovery
                    onTextChanged: createServer.requested = false
                }
                CordsField {
                    id: sshPort
                    Layout.fillWidth: true
                    text: "22"
                    placeholderText: "SSH port"
                    readOnly: !!createServer.recovery
                    validator: IntValidator { bottom: 1; top: 65535 }
                    onTextChanged: createServer.requested = false
                }
                CordsField {
                    id: sshUser
                    Layout.fillWidth: true
                    placeholderText: "SSH username"
                    readOnly: !!createServer.recovery
                    onTextChanged: createServer.requested = false
                }
                CordsComboBox {
                    id: sshAuthentication
                    Layout.fillWidth: true
                    Accessible.name: "SSH authentication method"
                    model: ["Private key", "SSH password", "SSH agent"]
                    onActivated: {
                        sshSecret.clear();
                        createServer.requested = false;
                    }
                }
                CordsButton {
                    id: selectSshKey
                    Layout.fillWidth: true
                    visible: sshAuthentication.currentIndex === 0
                    text: createServer.keyFile.toString().length ? "Change SSH private key" : "Choose or drop an SSH private key"
                    onClicked: chooseSshKey.open()
                    DropArea {
                        anchors.fill: parent
                        onDropped: drop => {
                            if (drop.hasUrls && drop.urls.length === 1) {
                                createServer.keyFile = drop.urls[0];
                                createServer.requested = false;
                            }
                        }
                    }
                }
                CordsLabel {
                    Layout.fillWidth: true
                    visible: selectSshKey.visible && text.length > 0
                    text: createServer.keyFile.toString()
                    textFormat: Text.PlainText
                }
                CordsField {
                    id: sshSecret
                    Layout.fillWidth: true
                    visible: sshAuthentication.currentIndex !== 2
                    placeholderText: sshAuthentication.currentIndex === 0 ? "Private key passphrase (if required)" : "SSH password"
                    echoMode: TextInput.Password
                    inputMethodHints: Qt.ImhSensitiveData | Qt.ImhNoPredictiveText
                }
                CordsButton {
                    text: "Test Connection"
                    primary: true
                    enabled: !shell.desktop.busy && sshHost.text.trim().length > 0 && sshUser.text.trim().length > 0
                             && sshPort.acceptableInput && (sshAuthentication.currentIndex === 0
                                 ? createServer.keyFile.toString().length > 0
                                 : sshAuthentication.currentIndex === 2 || sshSecret.text.length > 0)
                    onClicked: {
                        createServer.requested = true;
                        shell.desktop.testDeployment(sshHost.text, Number(sshPort.text), sshUser.text,
                                                     sshAuthentication.currentIndex, createServer.keyFile, sshSecret.text);
                        sshSecret.clear();
                    }
                }
                CordsLabel {
                    Layout.fillWidth: true
                    visible: createServer.hasResult && text.length > 0
                    text: shell.desktop.state.error || ""
                    textFormat: Text.PlainText
                }
                CordsLabel {
                    Layout.fillWidth: true
                    visible: createServer.hasResult && !!createServer.preflight.fingerprint
                    textFormat: Text.PlainText
                    text: (createServer.preflight.previous ? "SSH host key changed. Verify the replacement with the host operator.\n"
                                                       : "Verify the SSH host fingerprint with the host operator.\n")
                          + createServer.preflight.host + ":" + createServer.preflight.port + " (" + createServer.preflight.algorithm + ")\n"
                          + createServer.preflight.fingerprint
                          + (createServer.preflight.previous ? "\nPreviously trusted: " + createServer.preflight.previous : "")
                }
                CordsButton {
                    visible: createServer.hasResult && !!createServer.preflight.fingerprint
                    text: "Trust verified SSH host key"
                    onClicked: shell.desktop.confirmDeploymentHost(createServer.preflight.fingerprint)
                }
                CordsLabel {
                    Layout.fillWidth: true
                    visible: createServer.hasResult && !!createServer.preflight.architecture
                    textFormat: Text.PlainText
                    text: "SSH authenticated: " + createServer.preflight.distribution + " "
                        + createServer.preflight.distributionVersion + " (" + createServer.preflight.architecture + ")\n"
                        + (createServer.preflight.docker ? "Docker command found." : "Docker command unavailable.") + " "
                        + (createServer.preflight.compose ? "Compose available." : "Compose unavailable.") + " "
                        + (createServer.preflight.dockerAccess ? "The account can access Docker." : "Docker access was unavailable.")
                }
                CordsLabel {
                    Layout.fillWidth: true
                    visible: createServer.hasResult && !!createServer.preflight.architecture
                    text: createServer.preflight.root ? "The SSH account is root."
                          : createServer.preflight.passwordlessSudo ? "Passwordless sudo passed the access check."
                          : createServer.preflight.sudoVerified ? "Sudo password verified for this session." : ""
                }
                CordsButton {
                    visible: createServer.hasResult && !!createServer.preflight.architecture
                             && !createServer.preflight.root && !createServer.preflight.passwordlessSudo
                             && !createServer.preflight.sudoVerified
                             && !(createServer.preflight.dockerAccess && createServer.preflight.compose)
                    text: "Verify sudo access"
                    onClicked: deploymentSudo.open()
                }
                CordsField {
                    id: deploymentOrigin
                    Layout.fillWidth: true
                    visible: !createServer.recovery && createServer.hasResult && !!createServer.preflight.architecture
                    placeholderText: "Public HTTPS origin, including port if needed"
                    help: "Example: https://cords.example.com:4848"
                }
                CordsField {
                    id: deploymentImage
                    Layout.fillWidth: true
                    visible: deploymentOrigin.visible
                    placeholderText: "Official Cords image digest (optional)"
                    help: "Leave blank to use the latest official release. The host must have Cosign available."
                }
                CordsButton {
                    visible: deploymentOrigin.visible
                    enabled: !shell.desktop.busy && serverDisplayName.text.trim().length > 0
                             && deploymentOrigin.text.trim().length > 0
                             && (deploymentRouting.currentIndex === 0 || backendHttpsPort.acceptableInput)
                             && (certificateMode.currentIndex === 0
                                 || (certificateChain.file.toString().length > 0
                                     && certificateKey.file.toString().length > 0
                                     && (deploymentRouting.currentIndex !== 1 || certificateUpstream.text.trim().length > 0)))
                    text: "Review installation"
                    primary: true
                    onClicked: {
                        createServer.reviewRequested = true;
                        shell.desktop.prepareDeployment(serverDisplayName.text, deploymentOrigin.text,
                            deploymentImage.text, nativeMethod.checked,
                            deploymentRouting.currentIndex === 0 ? 0 : Number(backendHttpsPort.text),
                            deploymentRouting.currentIndex === 1,
                            certificateMode.currentIndex === 0
                                ? [certificateNames.text, deploymentRouting.currentIndex === 1 ? certificateUpstream.text : ""]
                                    .filter(name => name.trim().length > 0).join(",")
                                : "",
                            certificateMode.currentIndex === 0 ? certificateOrganization.text : "",
                            certificateMode.currentIndex === 1 ? certificateChain.file : "",
                            certificateMode.currentIndex === 1 ? certificateKey.file : "",
                            certificateMode.currentIndex === 1 ? certificateCa.file : "",
                            certificateUpstream.text, nginxBackend.text);
                    }
                }
                CordsCheck {
                    id: showDeploymentAdvanced
                    objectName: "deploymentAdvanced"
                    text: "Advanced"
                    visible: !createServer.recovery
                }
                ColumnLayout {
                    Layout.fillWidth: true
                    visible: showDeploymentAdvanced.visible && showDeploymentAdvanced.checked
                    ButtonGroup { id: deploymentMethods }
                    RadioButton {
                        id: dockerMethod
                        ButtonGroup.group: deploymentMethods
                        text: "Docker (Recommended)"
                        checked: true
                    }
                    RadioButton {
                        id: nativeMethod
                        objectName: "nativeInstallationMethod"
                        ButtonGroup.group: deploymentMethods
                        text: "Native installation"
                        enabled: !!createServer.preflight.nativeAvailable
                        onEnabledChanged: if (!enabled) dockerMethod.checked = true
                    }
                    CordsLabel {
                        Layout.fillWidth: true
                        text: createServer.preflight.nativeStatus || "Test the SSH connection to check native compatibility."
                    }
                    CordsLabel { text: "HTTPS routing" }
                    CordsComboBox {
                        id: deploymentRouting
                        Layout.fillWidth: true
                        model: ["Direct HTTPS", "Reverse proxy with HTTPS upstream", "Reverse proxy with TLS passthrough"]
                    }
                    CordsField {
                        id: backendHttpsPort
                        Layout.fillWidth: true
                        visible: deploymentRouting.currentIndex !== 0
                        text: "4848"
                        placeholderText: "HTTPS upstream port"
                        validator: IntValidator { bottom: 1; top: 65535 }
                        inputMethodHints: Qt.ImhDigitsOnly
                    }
                    CordsComboBox {
                        id: certificateMode
                        Layout.fillWidth: true
                        model: ["Automatically generate a certificate (Recommended)", "Use my own certificate"]
                    }
                    DeploymentCertificateFile {
                        id: certificateChain
                        Layout.fillWidth: true
                        visible: certificateMode.currentIndex === 1
                        label: "Choose or drop the certificate chain"
                    }
                    DeploymentCertificateFile {
                        id: certificateKey
                        Layout.fillWidth: true
                        visible: certificateMode.currentIndex === 1
                        label: "Choose or drop the private key"
                    }
                    DeploymentCertificateFile {
                        id: certificateCa
                        Layout.fillWidth: true
                        visible: certificateMode.currentIndex === 1
                        label: "Choose or drop the CA bundle (optional)"
                    }
                    CordsField {
                        id: certificateUpstream
                        Layout.fillWidth: true
                        visible: deploymentRouting.currentIndex === 1
                        placeholderText: "Certificate DNS name or IP used by the proxy"
                        help: "Use a DNS name for Nginx verification, even when Nginx connects to a private IP address."
                    }
                    CordsField {
                        id: certificateNames
                        visible: certificateMode.currentIndex === 0
                        Layout.fillWidth: true
                        placeholderText: "Additional certificate DNS names and IP addresses"
                        help: "Separate names and addresses with commas. The public server name is included automatically."
                    }
                    CordsField {
                        id: certificateOrganization
                        visible: certificateMode.currentIndex === 0
                        Layout.fillWidth: true
                        placeholderText: "Certificate organization (optional)"
                    }
                    CordsButton {
                        visible: deploymentRouting.currentIndex !== 0
                        text: "Nginx configuration example"
                        onClicked: nginxHelper.open()
                    }
                }
                }
                ColumnLayout {
                    Layout.fillWidth: true
                    visible: createServer.reviewing
                    CordsLabel {
                        Layout.fillWidth: true
                        text: createServer.preflight.planSummary || ""
                    }
                    CordsLabel {
                        Layout.fillWidth: true
                        visible: text.length > 0
                        text: createServer.preflight.stage || ""
                    }
                    CordsLabel {
                        Layout.fillWidth: true
                        visible: createServer.cancelRequested && shell.desktop.busy
                        text: "Stopping after the current operation."
                    }
                    CordsLabel {
                        Layout.fillWidth: true
                        visible: !shell.desktop.busy && text.length > 0
                        text: shell.desktop.state.error || ""
                    }
                    CordsField {
                        id: installSudoPassword
                        Layout.fillWidth: true
                        visible: !!createServer.preflight.planNeedsPassword && !createServer.preflight.finished && !shell.desktop.busy
                        placeholderText: "Sudo password for installation"
                        echoMode: TextInput.Password
                        inputMethodHints: Qt.ImhSensitiveData | Qt.ImhNoPredictiveText
                    }
                    CordsButton {
                        visible: !!createServer.preflight.planId && !shell.desktop.busy
                        enabled: !createServer.preflight.planNeedsPassword || installSudoPassword.text.length > 0
                        objectName: "confirmDeploymentInstallation"
                        text: createServer.preflight.backendReady ? "Retry endpoint verification"
                              : createServer.preflight.stage ? "Confirm and retry this installation" : "Confirm and install on host"
                        primary: true
                        onClicked: {
                            createServer.cancelRequested = false;
                            shell.desktop.applyDeployment(createServer.preflight.planId, installSudoPassword.text);
                            installSudoPassword.clear();
                        }
                    }
                    CordsLabel {
                        Layout.fillWidth: true
                        visible: !!createServer.preflight.backendReady && !createServer.preflight.finished && !shell.desktop.busy
                        text: "The backend is installed and ready. Check the client-facing HTTPS endpoint and DNS, then retry verification to enroll the owner."
                    }
                    CordsButton {
                        visible: deploymentRouting.currentIndex !== 0 && !createServer.preflight.finished && !shell.desktop.busy
                        text: "Nginx configuration example"
                        onClicked: nginxHelper.open()
                    }
                    CordsButton {
                        visible: !!createServer.preflight.backendReady && !createServer.preflight.finished && !shell.desktop.busy
                        text: "Saved deployments"
                        onClicked: {
                            createServer.reviewRequested = false;
                            createServer.requested = false;
                            shell.desktop.closeDeploymentPreflight();
                        }
                    }
                    CordsButton {
                        visible: !createServer.preflight.stage && !shell.desktop.busy
                        text: "Back to configuration"
                        onClicked: createServer.reviewRequested = false
                    }
                    CordsButton {
                        text: "Stop after current operation"
                        visible: shell.desktop.busy && !!createServer.preflight.planId
                        enabled: !createServer.cancelRequested
                        onClicked: {
                            createServer.cancelRequested = true;
                            shell.desktop.cancelDeployment();
                        }
                    }
                }
                CordsButton {
                    visible: !shell.desktop.busy
                    text: createServer.preflight.finished ? "Done" : "Close"
                    onClicked: createServer.close()
                }
            }
        }
    }
    CordsDialog {
        id: dismissRecovery
        title: "Dismiss saved deployment?"
        ColumnLayout {
            width: parent.width
            CordsLabel {
                Layout.fillWidth: true
                text: "Cords will remove the local recovery record. The remote server and its data will remain in place."
            }
            CordsButton {
                text: "Dismiss local record"
                onClicked: {
                    shell.desktop.dismissDeployment(createServer.recoveryId);
                    createServer.recoveryId = "";
                    createServer.authenticateRecovery = false;
                    dismissRecovery.close();
                }
            }
            CordsButton { text: "Cancel"; onClicked: dismissRecovery.close() }
        }
    }
    CordsDialog {
        id: nginxHelper
        title: "Nginx configuration example"
        property string saveError: ""
        property string originalBackendAddress: ""
        readonly property string recordId: createServer.recoveryId || (createServer.preflight.backendReady
            ? (createServer.preflight.planId || "") : "")
        readonly property string backendCertificate: createServer.recovery
            ? createServer.recovery.certificate : (createServer.preflight.backendCertificatePem || "")
        readonly property string example: shell.desktop.nginxExample(
            deploymentOrigin.text, nginxBackend.text || sshHost.text, Number(backendHttpsPort.text),
            deploymentRouting.currentIndex, certificateUpstream.text)
        onOpened: {
            saveError = "";
            originalBackendAddress = nginxBackend.text;
        }
        onClosed: {
            if (recordId && nginxBackend.text !== originalBackendAddress)
                shell.desktop.saveDeploymentProxyAddress(recordId, nginxBackend.text.trim());
        }
        FileDialog {
            id: saveNginx
            title: "Save Nginx configuration example"
            fileMode: FileDialog.SaveFile
            defaultSuffix: "conf"
            nameFilters: ["Nginx configuration (*.conf)"]
            onAccepted: nginxHelper.saveError = shell.desktop.saveDeploymentText(selectedFile, nginxHelper.example)
                ? "" : "Could not save the configuration example."
        }
        FileDialog {
            id: saveBackendCertificate
            title: "Save the public backend certificate"
            fileMode: FileDialog.SaveFile
            defaultSuffix: "pem"
            nameFilters: ["PEM certificate (*.pem)"]
            onAccepted: nginxHelper.saveError = shell.desktop.saveDeploymentText(
                selectedFile, nginxHelper.backendCertificate)
                ? "" : "Could not save the public backend certificate."
        }
        ColumnLayout {
            width: parent.width
            CordsLabel {
                Layout.fillWidth: true
                text: "This example uses the public origin, routing mode, and backend port from Create a Server."
            }
            CordsField {
                id: nginxBackend
                Layout.fillWidth: true
                placeholderText: "Backend hostname or private IP address"
                help: "Leave blank to use the SSH host. Enter the address reachable from Nginx."
            }
            CordsLabel {
                Layout.fillWidth: true
                text: deploymentRouting.currentIndex === 1
                    ? "Set frontend certificate paths and mount the backend CA or the generated public certificate in Nginx. Validate the configuration before reloading."
                    : "Place the example in the Nginx stream context. For a shared listener, merge the backend into its existing SNI routing."
            }
            CordsLabel {
                Layout.fillWidth: true
                visible: !nginxHelper.example
                text: "Enter a public HTTPS hostname and a valid backend address. HTTPS upstream mode also needs the backend certificate DNS name."
            }
            ScrollView {
                Layout.fillWidth: true
                Layout.preferredHeight: 220
                visible: !!nginxHelper.example
                TextArea {
                    text: nginxHelper.example
                    readOnly: true
                    selectByMouse: true
                    wrapMode: TextEdit.NoWrap
                }
            }
            CordsLabel { visible: !!nginxHelper.saveError; text: nginxHelper.saveError }
            GridLayout {
                Layout.fillWidth: true
                columns: 2
                CordsButton {
                    Layout.fillWidth: true
                    text: "Copy configuration"
                    enabled: !!nginxHelper.example
                    onClicked: shell.desktop.copy(nginxHelper.example)
                }
                CordsButton {
                    Layout.fillWidth: true
                    text: "Save example"
                    enabled: !!nginxHelper.example
                    onClicked: saveNginx.open()
                }
                CordsButton {
                    Layout.fillWidth: true
                    text: "Save backend certificate"
                    visible: deploymentRouting.currentIndex === 1 && !!nginxHelper.backendCertificate
                    onClicked: saveBackendCertificate.open()
                }
                CordsButton {
                    Layout.fillWidth: true
                    text: "Close"
                    onClicked: nginxHelper.close()
                }
            }
        }
    }
    CordsDialog {
        id: deploymentSudo
        title: "Verify sudo access"
        onOpened: sudoPassword.forceActiveFocus()
        onClosed: sudoPassword.clear()
        ColumnLayout {
            width: parent.width
            CordsField {
                id: sudoPassword
                Layout.fillWidth: true
                placeholderText: "Sudo password"
                echoMode: TextInput.Password
                inputMethodHints: Qt.ImhSensitiveData | Qt.ImhNoPredictiveText
            }
            CordsButton {
                text: "Verify"
                primary: true
                enabled: sudoPassword.text.length > 0 && !shell.desktop.busy
                onClicked: {
                    shell.desktop.verifyDeploymentSudo(sudoPassword.text);
                    sudoPassword.clear();
                    deploymentSudo.close();
                }
            }
            CordsButton { text: "Cancel"; onClicked: deploymentSudo.close() }
        }
    }
    CordsDialog {
        id: joinServer
        objectName: "joinServerDialog"
        title: "Connect to a Cords server"
        property bool checking: false
        readonly property string verifiedOrigin: shell.desktop.state.joinOrigin || ""
        onAboutToShow: checking = false
        FileDialog {
            id: chooseJoinCertificate
            title: "Choose a server certificate or local CA"
            fileMode: FileDialog.OpenFile
            nameFilters: ["PEM certificates (*.pem *.crt *.cer)", "All files (*)"]
            onAccepted: {
                if (joinServer.opened && !shell.desktop.busy) {
                    joinServer.checking = true;
                    shell.desktop.inspectJoinCertificate(origin.text.trim(), selectedFile);
                }
            }
        }
        ColumnLayout {
            width: parent.width
            spacing: 12
            CordsLabel {
                text: "Verify the server before requesting admission. Your public name and signed profile picture may be shared with server staff for review."
                Layout.fillWidth: true
            }
            CordsField {
                id: origin
                placeholderText: "https://community.example:4848"
                Layout.fillWidth: true
                enabled: !shell.desktop.busy
                onTextChanged: joinServer.checking = false
            }
            CordsLabel {
                visible: joinServer.checking && !shell.desktop.busy && joinServer.verifiedOrigin.length === 0
                text: shell.desktop.state.error || ""
                Layout.fillWidth: true
            }
            ColumnLayout {
                visible: joinServer.checking && !shell.desktop.busy && joinServer.verifiedOrigin.length > 0
                Layout.fillWidth: true
                CordsLabel {
                    Layout.fillWidth: true
                    text: "Verified HTTPS endpoint: " + joinServer.verifiedOrigin
                }
                CordsLabel {
                    Layout.fillWidth: true
                    textFormat: Text.PlainText
                    text: "Server-signed name: " + (shell.desktop.state.joinName || "")
                }
                CordsLabel {
                    Layout.fillWidth: true
                    text: "Certificate trust: " + (shell.desktop.state.joinCertificateTrust || "")
                }
                CordsLabel {
                    Layout.fillWidth: true
                    text: "Server-signed ownership state: " + (shell.desktop.state.joinOwnership || "")
                }
                CordsLabel {
                    Layout.fillWidth: true
                    visible: text.length > 0
                    text: shell.desktop.state.joinDescription || ""
                    textFormat: Text.PlainText
                }
                CordsLabel {
                    Layout.fillWidth: true
                    visible: !!shell.desktop.state.joinOwner
                    text: "Server-signed owner account: " + (shell.desktop.state.joinOwner || "")
                }
                CordsLabel {
                    Layout.fillWidth: true
                    text: "TLS public key (SHA-256): " + (shell.desktop.state.joinTlsKey || "")
                }
                CordsLabel {
                    Layout.fillWidth: true
                    text: "Cords signing identity: " + (shell.desktop.state.joinServerId || "")
                }
            }
            CordsButton {
                text: joinServer.checking && joinServer.verifiedOrigin.length > 0
                      ? "Confirm identity and request admission" : "Verify server identity"
                primary: true
                enabled: !shell.desktop.busy && origin.text.trim().length > 0
                onClicked: {
                    if (joinServer.checking && joinServer.verifiedOrigin.length > 0) {
                        shell.desktop.confirmJoin(joinServer.verifiedOrigin);
                        joinServer.close();
                    } else {
                        joinServer.checking = true;
                        shell.desktop.inspectJoin(origin.text.trim());
                    }
                }
            }
            CordsButton {
                text: "Verify using a certificate file"
                enabled: !shell.desktop.busy && origin.text.trim().length > 0
                onClicked: chooseJoinCertificate.open()
            }
            CordsButton {
                text: "Cancel"
                onClicked: joinServer.close()
            }
        }
    }
    CordsDialog {
        id: interaction
        objectName: "messageInteraction"
        property var handoff: 0
        property var ownReactions: []
        property string scope: ""
        property string mode: ""
        property string targetId: ""
        property bool submitting: false
        property var choices: []
        readonly property bool writing: mode === "Reply" || mode === "Mention" || mode === "Edit"
        title: mode
        function begin(kind, row) {
            mode = kind;
            scope = shell.draftScope;
            ownReactions = (row.reactions || []).filter(r => r.mine).map(r => r.emoji);
            targetId = row.id || "";
            actionText.text = kind === "Edit" ? row.body : "";
            const items = [];
            if (kind === "Mention" || kind === "Reply") {
                items.push({id: "", label: kind === "Mention" ? "Choose a member" : "No mention"});
                for (let i = 0; i < shell.desktop.members.count; ++i) {
                    const member = shell.desktop.members.get(i);
                    const label = member.name && member.name !== member.id
                        ? member.name + " · " + member.id.slice(0, 12) : member.id;
                    items.push({id: member.id, label: "@" + label});
                }
            }
            memberSearch.clear();
            choices = items;
            mentionChoice.currentIndex = 0;
            open();
        }
        function clearContext() {
            scope = "";
            ownReactions = [];
            targetId = "";
            choices = [];
            memberSearch.clear();
            actionText.text = "";
            submitting = false;
            if (visible) close();
        }
        function submit() {
            if (!submitAction.enabled) return;
            handoff = shell.desktop.state.recordedInteraction || 0;
            submitting = true;
            if (mode === "Edit")
                shell.desktop.editMessage(shell.route, targetId, actionText.text);
            else if (mode === "Delete")
                shell.desktop.deleteMessage(shell.route, targetId);
            else
                shell.desktop.referenceMessage(shell.route, actionText.text, targetId, mentionChoice.currentValue || "");
        }
        onClosed: clearContext()
        onOpened: {
            if (mode === "Mention") memberSearch.forceActiveFocus();
            else if (writing) actionText.forceActiveFocus();
        }
        Connections {
            target: shell.desktop
            function onStateChanged() {
                if (!interaction.submitting) return;
                if ((shell.desktop.state.recordedInteraction || 0) !== interaction.handoff) {
                    interaction.close();
                } else if (!shell.desktop.busy) {
                    interaction.submitting = false;
                }
            }
        }
        ColumnLayout {
            width: parent.width
            spacing: 10
            CordsLabel {
                Layout.fillWidth: true
                visible: !!interaction.targetId
                text: interaction.targetId ? shell.previewTitle(interaction.targetId) : ""
                color: Theme.secondary
                wrapMode: Text.WrapAnywhere
                maximumLineCount: 3
                elide: Text.ElideRight
            }
            ListView {
                Layout.fillWidth: true
                Layout.preferredHeight: Math.min(320, shell.height * 0.5)
                visible: interaction.mode === "Pinned messages"
                clip: true
                model: shell.desktop.state.pinnedIds || []
                delegate: CordsButton {
                    required property string modelData
                    width: ListView.view.width
                    text: shell.previewTitle(modelData)
                    quiet: true
                    onClicked: {
                        const id = modelData;
                        interaction.close();
                        shell.jumpTo(id);
                    }
                }
            }
            Flow {
                Layout.fillWidth: true
                visible: interaction.mode === "React"
                spacing: 6
                Repeater {
                    model: ["👍", "❤️", "😂", "🎉", "👀", "✅"]
                    delegate: CordsButton {
                        required property string modelData
                        text: modelData
                        readonly property bool mine: interaction.ownReactions.includes(modelData)
                        Accessible.name: (mine ? "Remove reaction " : "Add reaction ") + text
                        primary: mine
                        help: mine ? "Remove your reaction" : "Add reaction"
                        enabled: shell.actionsAllowed && interaction.scope === shell.draftScope
                        onClicked: {
                            shell.desktop.react(shell.route, interaction.targetId, modelData, !mine);
                            interaction.close();
                        }
                    }
                }
            }
            CordsField {
                id: memberSearch
                objectName: "mentionSearch"
                Layout.fillWidth: true
                visible: mentionChoice.visible && (interaction.mode === "Mention" || interaction.choices.length > 6)
                placeholderText: "Find a member by name or account ID"
                readOnly: interaction.submitting
                onTextChanged: mentionChoice.currentIndex = 0
                onAccepted: {
                    if (mentionChoice.count === 2) {
                        mentionChoice.currentIndex = 1;
                        actionText.forceActiveFocus();
                    } else if (mentionChoice.count > 1) {
                        mentionChoice.forceActiveFocus();
                        mentionChoice.popup.open();
                    }
                }
            }
            CordsLabel {
                visible: memberSearch.visible && !!memberSearch.text && mentionChoice.count === 1
                text: "No matching member"
                color: Theme.secondary
            }
            CordsComboBox {
                id: mentionChoice
                objectName: "mentionChoice"
                Layout.fillWidth: true
                visible: interaction.mode === "Mention" || interaction.mode === "Reply"
                model: {
                    const term = memberSearch.text.trim().replace(/^@/, "").toLowerCase();
                    return term ? interaction.choices.filter(item => !item.id ||
                        item.label.toLowerCase().includes(term) || item.id.toLowerCase().includes(term)) : interaction.choices;
                }
                enabled: !interaction.submitting && count > 1
                textRole: "label"
                valueRole: "id"
                Accessible.name: "Mention an account"
            }
            ScrollView {
                visible: interaction.writing
                Layout.fillWidth: true
                Layout.preferredHeight: Math.min(135, shell.height * 0.25)
                clip: true
                TextArea {
                    id: actionText
                    objectName: "interactionText"
                    Accessible.name: interaction.mode + " text"
                    placeholderText: "Write a message…"
                    textFormat: TextEdit.PlainText
                    wrapMode: TextEdit.Wrap
                    color: Theme.text
                    readOnly: interaction.submitting
                    Keys.onPressed: event => {
                        if ((event.key === Qt.Key_Return || event.key === Qt.Key_Enter) && (event.modifiers & Qt.ControlModifier)) {
                            interaction.submit();
                            event.accepted = true;
                        }
                    }
                }
            }
            CordsLabel {
                Layout.fillWidth: true
                visible: interaction.mode === "Delete"
                text: "Request deletion for everyone? This hides the message in supporting clients. Copies and original events may remain."
                color: Theme.warning
            }
            CordsLabel {
                Layout.fillWidth: true
                visible: !!shell.desktop.state.error
                text: shell.desktop.state.error || ""
                color: Theme.danger
            }
            RowLayout {
                CordsButton {
                    id: submitAction
                    objectName: "submitInteraction"
                    visible: interaction.writing || interaction.mode === "Delete"
                    text: interaction.mode === "Delete" ? "Request deletion" : interaction.mode === "Edit" ? "Save edit" : "Send"
                    primary: !destructive
                    destructive: interaction.mode === "Delete"
                    enabled: visible && !interaction.submitting && shell.actionsAllowed && interaction.scope === shell.draftScope
                        && (!interaction.writing || !!actionText.text.trim())
                        && (interaction.mode !== "Mention" || !!mentionChoice.currentValue)
                    onClicked: interaction.submit()
                }
                CordsButton { text: "Close"; onClicked: interaction.close() }
            }
        }
    }

    CordsDialog {
        id: createChannel
        title: "Create channel"
        onOpened: channelName.forceActiveFocus()
        onAboutToShow: {
            channelName.clear();
            publicChannel.checked = false;
        }
        ColumnLayout {
            width: parent.width
            spacing: 12
            CordsField {
                id: channelName
                onAccepted: {
                    if (createChannelAction.enabled)
                        createChannelAction.clicked();
                }
                placeholderText: "Channel name"
                maximumLength: 100
                Layout.fillWidth: true
            }
            CordsCheck {
                id: publicChannel
                text: "Public: messages readable by the server"
            }
            CordsLabel {
                text: "Confidentiality is permanent for this channel identity."
                Layout.fillWidth: true
            }
            CordsButton {
                id: createChannelAction
                text: "Create"
                primary: true
                enabled: !shell.desktop.busy && channelName.text.trim().length > 0
                onClicked: {
                    shell.desktop.createChannel(channelName.text, publicChannel.checked);
                    createChannel.close();
                }
            }
            CordsButton {
                text: "Cancel"
                onClicked: createChannel.close()
            }
        }
    }
    ServerClaim {
        id: serverClaim
        server: shell.desktop.state.server || ""
        ownership: shell.desktop.state.ownership || ""
        origin: shell.desktop.state.origin || ""
        operationBusy: shell.desktop.busy
        errorText: shell.desktop.state.error || ""
        onClaimRequested: code => shell.desktop.claimOwnership(code)
    }
    DirectInbox {
        id: inbox
        desktop: shell.desktop
    }
    AccountCard {
        id: accountCard
        onDirectRequested: account => inbox.launch(account)
        desktop: shell.desktop
        onRestoreMemberFocus: account => {
            if (shell.wide && shell.showMembers)
                memberRail.restoreAccountFocus(account);
            else if (memberDrawer.opened)
                drawerMembers.restoreAccountFocus(account);
        }
        onFullProfileRequested: account => {
            profile.account = account;
            profile.open();
        }
    }
    ProfilePopup {
        id: profile
        desktop: shell.desktop
    }
    CordsDialog {
        id: activity
        title: "Pending activity"
        ColumnLayout {
            width: parent.width
            spacing: 10
            CordsLabel {
                text: "Choose a conversation to open. Notifications hide message content unless you enabled previews."
                Layout.fillWidth: true
            }
            ListView {
                Layout.fillWidth: true
                Layout.preferredHeight: Math.min(300, Math.max(80, contentHeight))
                model: shell.desktop.notifications
                clip: true
                delegate: CordsButton {
                    required property var row
                    width: ListView.view.width
                    text: row.label
                    help: row.label
                    enabled: !shell.desktop.busy
                    onClicked: {
                        shell.desktop.activateAlert(row.id);
                        activity.close();
                    }
                }
                ScrollBar.vertical: ScrollBar {}
            }
            CordsLabel {
                visible: shell.desktop.notifications.count === 0
                text: "No pending activity."
            }
            CordsButton {
                text: "Close"
                onClicked: activity.close()
            }
        }
    }
    ConfirmDialog {
        id: confirmation
    }
}
