/* libatl_extra.so: native methods that ATL's api-impl patch adds and
 * the packaged libtranslation_layer_main.so does not have. TextView
 * loads it with System.loadLibrary, under the class loader that holds
 * ATL's own library, so ART finds these methods here. Only GTK calls:
 * GTK is already loaded in the process. */
#include <gtk/gtk.h>
#include <jni.h>

/* The label of a TextView's widget (a box with the label and the
 * compound drawables), or of a Button's (its box is the button's
 * child); NULL for other widgets (EditText's). */
static GtkLabel *find_label(GtkWidget *widget)
{
	if (GTK_IS_BUTTON(widget))
		widget = gtk_button_get_child(GTK_BUTTON(widget));
	if (!widget)
		return NULL;
	if (GTK_IS_LABEL(widget))
		return GTK_LABEL(widget);
	for (GtkWidget *child = gtk_widget_get_first_child(widget); child; child = gtk_widget_get_next_sibling(child))
		if (GTK_IS_LABEL(child))
			return GTK_LABEL(child);
	return NULL;
}

/* Android's Gravity: the horizontal bits are 0x07 (START and END add
 * 0x800000), the vertical bits 0x70. */
JNIEXPORT void JNICALL Java_android_widget_TextView_native_1setGravity(JNIEnv *env, jobject this, jlong widget_ptr, jint gravity)
{
	GtkLabel *label = widget_ptr ? find_label(GTK_WIDGET((void *)(intptr_t)widget_ptr)) : NULL;
	float xalign = 0.f, yalign = 0.f;
	GtkJustification justify = GTK_JUSTIFY_LEFT;

	if (!label)
		return;
	gboolean rtl = gtk_widget_get_direction(GTK_WIDGET(label)) == GTK_TEXT_DIR_RTL;

	switch (gravity & 0x07) {
		case 0x01: /* CENTER_HORIZONTAL */
			xalign = 0.5f;
			justify = GTK_JUSTIFY_CENTER;
			break;
		case 0x05: /* RIGHT or END */
			xalign = ((gravity & 0x800000) && rtl) ? 0.f : 1.f;
			justify = xalign ? GTK_JUSTIFY_RIGHT : GTK_JUSTIFY_LEFT;
			break;
		case 0x03: /* LEFT or START */
			xalign = ((gravity & 0x800000) && rtl) ? 1.f : 0.f;
			justify = xalign ? GTK_JUSTIFY_RIGHT : GTK_JUSTIFY_LEFT;
			break;
	}
	switch (gravity & 0x70) {
		case 0x10: /* CENTER_VERTICAL */
			yalign = 0.5f;
			break;
		case 0x50: /* BOTTOM */
			yalign = 1.f;
			break;
	}
	gtk_label_set_xalign(label, xalign);
	gtk_label_set_yalign(label, yalign);
	gtk_label_set_justify(label, justify);
	gtk_widget_set_hexpand(GTK_WIDGET(label), TRUE);
}

/* Touch passthrough (see View.touchPassthrough() in the api-impl patch).
 * GTK picks the widget for a touch by asking each widget's children
 * first, topmost first, then the widget's own contains(). ATL's
 * WrapperWidget (one per View) keeps GtkWidget's contains(); here it
 * also asks the View, so an empty layout stacked over other views lets
 * the pick go on below it, as Android does. The start of ATL's
 * WrapperWidget struct, up to the View it wraps: */
struct atl_wrapper {
	GtkWidget parent_instance;
	GtkWidget *child;
	GtkWidget *background;
	JavaVM *jvm;
	jobject jobj;
};

static gboolean (*wrapper_contains)(GtkWidget *, double, double);
static jmethodID touch_passthrough;

static gboolean passthrough_contains(GtkWidget *widget, double x, double y)
{
	struct atl_wrapper *wrapper = (struct atl_wrapper *)widget;
	JNIEnv *env = NULL;

	if (!wrapper_contains(widget, x, y))
		return FALSE;
	if (!wrapper->jvm || !wrapper->jobj || (*wrapper->jvm)->GetEnv(wrapper->jvm, (void **)&env, JNI_VERSION_1_6) != JNI_OK || !env)
		return TRUE;
	jboolean pass = (*env)->CallBooleanMethod(env, wrapper->jobj, touch_passthrough);
	if ((*env)->ExceptionCheck(env)) {
		(*env)->ExceptionClear(env);
		return TRUE;
	}
	return !pass;
}

JNIEXPORT jboolean JNICALL Java_android_view_View_nativeInstallTouchPassthrough(JNIEnv *env, jclass class)
{
	GType type = g_type_from_name("WrapperWidget");
	if (!type || !g_type_is_a(type, GTK_TYPE_WIDGET))
		return JNI_FALSE;
	touch_passthrough = (*env)->GetMethodID(env, class, "touchPassthrough", "()Z");
	if (!touch_passthrough) {
		(*env)->ExceptionClear(env);
		return JNI_FALSE;
	}
	GtkWidgetClass *klass = GTK_WIDGET_CLASS(g_type_class_ref(type));
	if (klass->contains != passthrough_contains) {
		wrapper_contains = klass->contains;
		klass->contains = passthrough_contains;
	}
	return JNI_TRUE;
}
