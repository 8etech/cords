import QtQml

QtObject {
    id: drafts
    property var entries: ({})
    property int revision: 0
    property var submission: null

    function textFor(scope) {
        return entries[scope]?.text ?? "";
    }

    function edit(scope, text) {
        entries[scope] = { text: text, revision: ++revision };
    }

    function begin(scope, recordedSubmission) {
        submission = { scope: scope, revision: entries[scope]?.revision, recorded: recordedSubmission };
    }

    // Return the affected scope only when its submitted version was removed.
    function reconcile(recordedSubmission, busy) {
        const pending = submission;
        if (!pending)
            return "";
        if (recordedSubmission === pending.recorded) {
            if (!busy)
                submission = null;
            return "";
        }
        submission = null;
        if (entries[pending.scope]?.revision !== pending.revision)
            return "";
        delete entries[pending.scope];
        return pending.scope;
    }
}
