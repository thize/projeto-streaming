import android.app.UiAutomation;
import android.os.Bundle;
import android.os.HandlerThread;
import android.os.Looper;
import android.view.accessibility.AccessibilityNodeInfo;
import java.io.BufferedReader;
import java.io.InputStreamReader;

/** ADB shell fixture only. Set the synthetic demo invitation atomically in Stream. */
public final class EnergyInvite {
    private static AccessibilityNodeInfo invitation(AccessibilityNodeInfo node) {
        if (node == null) return null;
        if (node.isEditable() && node.isPassword() && node.isFocused()) return node;
        for (int i=0; i<node.getChildCount(); i++) {
            AccessibilityNodeInfo result = invitation(node.getChild(i));
            if (result != null) return result;
        }
        return null;
    }

    public static void main(String[] args) throws Exception {
        Looper.prepareMainLooper();
        String token = new BufferedReader(new InputStreamReader(System.in)).readLine();
        if (!token.matches("[A-Za-z0-9_-]+[.][A-Za-z0-9_-]{43}")) throw new IllegalArgumentException();
        HandlerThread thread = new HandlerThread("energy-fixture");
        thread.start();
        try {
            Object connection = Class.forName("android.app.UiAutomationConnection").getConstructor().newInstance();
            UiAutomation ui = UiAutomation.class.getConstructor(Looper.class, Class.forName("android.app.IUiAutomationConnection"))
                .newInstance(thread.getLooper(), connection);
            UiAutomation.class.getMethod("connect").invoke(ui);
            try {
                AccessibilityNodeInfo field = null;
                for (int i=0; field == null && i<10; i++) {
                    Thread.sleep(150);
                    field = invitation(ui.getRootInActiveWindow());
                }
                if (field == null || !"local.stream.mobile".contentEquals(field.getPackageName())
                        || !field.isEditable() || !field.isPassword()) throw new IllegalStateException("Expected Stream invitation");
                Bundle text = new Bundle();
                text.putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, token);
                if (!field.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, text)) throw new IllegalStateException("Edit failed");
            } finally {
                UiAutomation.class.getMethod("disconnect").invoke(ui);
            }
        } finally {
            thread.quitSafely();
        }
        System.exit(0);
    }
}
