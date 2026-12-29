import QtQuick 2.6
import Sailfish.Silica 1.0
import "pages"

ApplicationWindow {
    id: app
    allowedOrientations: Orientation.Portrait

    property var messages: []
    property string modelStatusText: ""
    property string errorText: ""
    property var modelConfig: ({})
    property bool embeddedSupported: false
    property bool busy: false

    property Component mainPage: Component { MainPage { } }
    property Component settingsPage: Component { SettingsPage { } }
    property Component aboutPage: Component { AboutPage { } }

    function refresh() {
        if (typeof bridge === "undefined") return

        var parsedMessages = []
        try { parsedMessages = JSON.parse(bridge.messages) } catch (e) { parsedMessages = [] }
        if (JSON.stringify(parsedMessages) !== JSON.stringify(messages))
            messages = parsedMessages

        modelStatusText = bridge.model_status
        errorText = bridge.error
        embeddedSupported = bridge.embedded_supported

        var cfg = ({})
        try { cfg = JSON.parse(bridge.model_config) } catch (e) { cfg = ({}) }
        modelConfig = cfg
    }

    function sendText(text) {
        var message = ("" + text).trim()
        if (message.length === 0 || busy) return
        busy = true
        errorText = ""
        sendDelay.message = message
        sendDelay.restart()
    }

    function clearChat() {
        if (typeof bridge === "undefined") return
        bridge.clear_chat()
        refresh()
    }

    function saveModelConfig(url, modelName, ggufPath) {
        if (typeof bridge === "undefined") return "Bridge unavailable"
        var result = "" + bridge.set_model_config(url, modelName, ggufPath)
        refresh()
        return result
    }

    function clearError() {
        errorText = ""
        if (typeof bridge !== "undefined") bridge.clear_error()
    }

    Timer {
        id: sendDelay
        interval: 20
        repeat: false
        property string message: ""
        onTriggered: {
            if (typeof bridge !== "undefined")
                bridge.send_message(sendDelay.message)
            app.refresh()
            app.busy = false
        }
    }

    initialPage: app.mainPage

    cover: Component {
        CoverBackground {
            Column {
                anchors.centerIn: parent
                spacing: Theme.paddingSmall

                Image {
                    anchors.horizontalCenter: parent.horizontalCenter
                    source: Qt.resolvedUrl("../icon.png")
                    width: Theme.iconSizeMedium
                    height: Theme.iconSizeMedium
                    smooth: true
                    sourceSize.width: Theme.iconSizeMedium * 2
                    sourceSize.height: Theme.iconSizeMedium * 2
                }

                Label {
                    anchors.horizontalCenter: parent.horizontalCenter
                    width: parent.width
                    horizontalAlignment: Text.AlignHCenter
                    elide: Text.ElideRight
                    text: qsTr("Sailfish Assistant")
                    font.pixelSize: Theme.fontSizeExtraSmall
                }
            }

            CoverActionList {
                CoverAction {
                    iconSource: "image://theme/icon-cover-new"
                    onTriggered: {
                        app.activate()
                        app.clearChat()
                    }
                }
            }
        }
    }

    Component.onCompleted: {
        if (typeof bridge !== "undefined") bridge.init()
        app.refresh()
    }
}
