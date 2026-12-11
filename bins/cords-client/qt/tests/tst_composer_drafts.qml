import QtQuick
import QtTest
import "../qml" as Cords

TestCase {
    name: "ComposerDrafts"
    Component { id: factory; Cords.ComposerDrafts {} }
    property var drafts
    function init() { drafts = createTemporaryObject(factory, this) }

    function test_durable_handoff_only() {
        drafts.edit("alpha/route", "retain this")
        drafts.begin("alpha/route", 0)
        compare(drafts.reconcile(0, true), "")
        compare(drafts.reconcile(0, false), "")
        compare(drafts.textFor("alpha/route"), "retain this")

        drafts.begin("alpha/route", 0)
        // Ownership transfers even while transport is pending. Neither a
        // rejection nor an uncertain outcome can restore the submitted copy.
        compare(drafts.reconcile(1, true), "alpha/route")
        compare(drafts.textFor("alpha/route"), "")
        compare(drafts.reconcile(1, false), "")
        drafts.edit("alpha/route", "new message")
        compare(drafts.textFor("alpha/route"), "new message")
    }

    function test_scope_and_edit_version() {
        drafts.edit("alpha/one", "old message")
        drafts.begin("alpha/one", 4)
        drafts.edit("alpha/two", "other channel")
        drafts.edit("bravo/one", "other account")
        drafts.edit("alpha/one", "new typing")
        drafts.edit("alpha/one", "old message")
        compare(drafts.reconcile(5, true), "")
        compare(drafts.textFor("alpha/one"), "old message")
        drafts.begin("alpha/one", 5)
        compare(drafts.reconcile(6, true), "alpha/one")
        compare(drafts.textFor("alpha/one"), "")
        compare(drafts.textFor("alpha/two"), "other channel")
        compare(drafts.textFor("bravo/one"), "other account")
        const unlockedAgain = createTemporaryObject(factory, this)
        compare(unlockedAgain.textFor("alpha/two"), "")
    }
}
