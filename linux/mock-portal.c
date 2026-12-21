// Minimal XDG Desktop Portal ScreenCast mock for headless Debian VM testing.
// Claims org.freedesktop.portal.Desktop on the session D-Bus, answers
// CreateSession/SelectSources/Start/OpenPipeWireRemote (passing a real Unix
// socket fd to $XDG_RUNTIME_DIR/pipewire-0), and emits Session.Closed on SIGUSR1.
// MOCK_PORTAL_REFUSE=1 simulates user denial (Response code 1) at Start.
#include <dbus/dbus.h>
#include <errno.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>

static volatile sig_atomic_t g_revoke = 0;
static volatile sig_atomic_t g_quit = 0;
static char g_session_path[256] = {0};
static char g_client_name[128] = {0};
static unsigned g_node_id = 0;
static int g_refuse = 0;

static void on_sigusr1(int sig) {
    (void)sig;
    g_revoke = 1;
}

static void on_sigterm(int sig) {
    (void)sig;
    g_quit = 1;
}

static void build_request_path(char *out, size_t cap, const char *sender, const char *token) {
    char clean[128];
    size_t j = 0;
    for (size_t i = 0; sender && sender[i] && j + 1 < sizeof(clean); ++i) {
        if (sender[i] == ':')
            continue;
        clean[j++] = (sender[i] == '.' || sender[i] == '-') ? '_' : sender[i];
    }
    clean[j] = '\0';
    snprintf(out, cap, "/org/freedesktop/portal/desktop/request/%s/%s", clean, token && token[0] ? token : "t1");
}

static void extract_token(DBusMessageIter *dict, const char *wanted, char *out, size_t cap) {
    if (!dict || dbus_message_iter_get_arg_type(dict) != DBUS_TYPE_ARRAY)
        return;
    DBusMessageIter entry;
    dbus_message_iter_recurse(dict, &entry);
    while (dbus_message_iter_get_arg_type(&entry) == DBUS_TYPE_DICT_ENTRY) {
        DBusMessageIter kv, var;
        const char *key = NULL;
        dbus_message_iter_recurse(&entry, &kv);
        if (dbus_message_iter_get_arg_type(&kv) == DBUS_TYPE_STRING) {
            dbus_message_iter_get_basic(&kv, &key);
            if (key && !strcmp(key, wanted) && dbus_message_iter_next(&kv) &&
                dbus_message_iter_get_arg_type(&kv) == DBUS_TYPE_VARIANT) {
                dbus_message_iter_recurse(&kv, &var);
                if (dbus_message_iter_get_arg_type(&var) == DBUS_TYPE_STRING) {
                    const char *val = NULL;
                    dbus_message_iter_get_basic(&var, &val);
                    if (val)
                        snprintf(out, cap, "%s", val);
                }
            }
        }
        dbus_message_iter_next(&entry);
    }
}

static void send_handle_reply(DBusConnection *conn, DBusMessage *msg, const char *path) {
    DBusMessage *reply = dbus_message_new_method_return(msg);
    DBusMessageIter it;
    dbus_message_iter_init_append(reply, &it);
    dbus_message_iter_append_basic(&it, DBUS_TYPE_OBJECT_PATH, &path);
    dbus_connection_send(conn, reply, NULL);
    dbus_message_unref(reply);
}

static void emit_response(DBusConnection *conn, const char *req_path, const char *dest,
                          dbus_uint32_t code, const char *session_handle, int include_stream) {
    DBusMessage *sig = dbus_message_new_signal(req_path, "org.freedesktop.portal.Request", "Response");
    if (dest && dest[0])
        dbus_message_set_destination(sig, dest);
    DBusMessageIter it, dict, entry, var;
    dbus_message_iter_init_append(sig, &it);
    dbus_message_iter_append_basic(&it, DBUS_TYPE_UINT32, &code);
    dbus_message_iter_open_container(&it, DBUS_TYPE_ARRAY, "{sv}", &dict);
    if (session_handle && session_handle[0]) {
        const char *k = "session_handle";
        dbus_message_iter_open_container(&dict, DBUS_TYPE_DICT_ENTRY, NULL, &entry);
        dbus_message_iter_append_basic(&entry, DBUS_TYPE_STRING, &k);
        dbus_message_iter_open_container(&entry, DBUS_TYPE_VARIANT, "s", &var);
        dbus_message_iter_append_basic(&var, DBUS_TYPE_STRING, &session_handle);
        dbus_message_iter_close_container(&entry, &var);
        dbus_message_iter_close_container(&dict, &entry);
    }
    if (include_stream) {
        const char *k = "streams";
        DBusMessageIter arr, st, props, pentry, pvar;
        dbus_message_iter_open_container(&dict, DBUS_TYPE_DICT_ENTRY, NULL, &entry);
        dbus_message_iter_append_basic(&entry, DBUS_TYPE_STRING, &k);
        dbus_message_iter_open_container(&entry, DBUS_TYPE_VARIANT, "a(ua{sv})", &var);
        dbus_message_iter_open_container(&var, DBUS_TYPE_ARRAY, "(ua{sv})", &arr);
        dbus_message_iter_open_container(&arr, DBUS_TYPE_STRUCT, NULL, &st);
        dbus_uint32_t node = g_node_id;
        dbus_message_iter_append_basic(&st, DBUS_TYPE_UINT32, &node);
        dbus_message_iter_open_container(&st, DBUS_TYPE_ARRAY, "{sv}", &props);
        const char *sk = "source_type";
        dbus_uint32_t monitor = 1;
        dbus_message_iter_open_container(&props, DBUS_TYPE_DICT_ENTRY, NULL, &pentry);
        dbus_message_iter_append_basic(&pentry, DBUS_TYPE_STRING, &sk);
        dbus_message_iter_open_container(&pentry, DBUS_TYPE_VARIANT, "u", &pvar);
        dbus_message_iter_append_basic(&pvar, DBUS_TYPE_UINT32, &monitor);
        dbus_message_iter_close_container(&pentry, &pvar);
        dbus_message_iter_close_container(&props, &pentry);
        dbus_message_iter_close_container(&st, &props);
        dbus_message_iter_close_container(&arr, &st);
        dbus_message_iter_close_container(&var, &arr);
        dbus_message_iter_close_container(&entry, &var);
        dbus_message_iter_close_container(&dict, &entry);
    }
    dbus_message_iter_close_container(&it, &dict);
    dbus_connection_send(conn, sig, NULL);
    dbus_message_unref(sig);
    dbus_connection_flush(conn);
}

static void emit_session_closed(DBusConnection *conn) {
    if (!g_session_path[0])
        return;
    DBusMessage *sig = dbus_message_new_signal(g_session_path, "org.freedesktop.portal.Session", "Closed");
    if (g_client_name[0])
        dbus_message_set_destination(sig, g_client_name);
    DBusMessageIter it, dict;
    dbus_message_iter_init_append(sig, &it);
    dbus_message_iter_open_container(&it, DBUS_TYPE_ARRAY, "{sv}", &dict);
    dbus_message_iter_close_container(&it, &dict);
    dbus_connection_send(conn, sig, NULL);
    dbus_message_unref(sig);
    dbus_connection_flush(conn);
    fprintf(stderr, "mock-portal: emitted Session.Closed for %s\n", g_session_path);
    fflush(stderr);
    g_session_path[0] = '\0';
}

static int connect_pipewire(void) {
    const char *runtime = getenv("XDG_RUNTIME_DIR");
    if (!runtime || !runtime[0])
        runtime = "/run";
    int fd = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
    if (fd < 0)
        return -1;
    struct sockaddr_un addr;
    memset(&addr, 0, sizeof(addr));
    addr.sun_family = AF_UNIX;
    snprintf(addr.sun_path, sizeof(addr.sun_path), "%s/pipewire-0", runtime);
    if (connect(fd, (struct sockaddr *)&addr, sizeof(addr)) < 0) {
        fprintf(stderr, "mock-portal: connect %s failed: %s\n", addr.sun_path, strerror(errno));
        close(fd);
        return -1;
    }
    return fd;
}

static void append_prop_u32(DBusMessageIter *dict, const char *key, dbus_uint32_t value) {
    DBusMessageIter entry, var;
    dbus_message_iter_open_container(dict, DBUS_TYPE_DICT_ENTRY, NULL, &entry);
    dbus_message_iter_append_basic(&entry, DBUS_TYPE_STRING, &key);
    dbus_message_iter_open_container(&entry, DBUS_TYPE_VARIANT, "u", &var);
    dbus_message_iter_append_basic(&var, DBUS_TYPE_UINT32, &value);
    dbus_message_iter_close_container(&entry, &var);
    dbus_message_iter_close_container(dict, &entry);
}

int main(int argc, char **argv) {
    if (argc >= 2)
        g_node_id = (unsigned)strtoul(argv[1], NULL, 10);
    const char *refuse = getenv("MOCK_PORTAL_REFUSE");
    g_refuse = refuse && !strcmp(refuse, "1");

    signal(SIGUSR1, on_sigusr1);
    signal(SIGTERM, on_sigterm);
    signal(SIGINT, on_sigterm);

    DBusError err;
    dbus_error_init(&err);
    DBusConnection *conn = dbus_bus_get(DBUS_BUS_SESSION, &err);
    if (!conn) {
        fprintf(stderr, "mock-portal: dbus_bus_get failed: %s\n", err.message);
        return 1;
    }
    int rc = dbus_bus_request_name(conn, "org.freedesktop.portal.Desktop",
                                   DBUS_NAME_FLAG_REPLACE_EXISTING, &err);
    if (rc != DBUS_REQUEST_NAME_REPLY_PRIMARY_OWNER) {
        fprintf(stderr, "mock-portal: request_name failed (%d): %s\n", rc, err.message ? err.message : "");
        return 1;
    }
    fprintf(stderr, "mock-portal: READY node=%u refuse=%d\n", g_node_id, g_refuse);
    fflush(stderr);

    while (!g_quit) {
        if (g_revoke) {
            g_revoke = 0;
            emit_session_closed(conn);
        }
        dbus_connection_read_write(conn, 100);
        DBusMessage *msg;
        while ((msg = dbus_connection_pop_message(conn)) != NULL) {
            if (dbus_message_get_type(msg) != DBUS_MESSAGE_TYPE_METHOD_CALL) {
                dbus_message_unref(msg);
                continue;
            }
            const char *iface = dbus_message_get_interface(msg);
            const char *member = dbus_message_get_member(msg);
            const char *sender = dbus_message_get_sender(msg);
            if (!iface || !member) {
                dbus_message_unref(msg);
                continue;
            }

            if (!strcmp(iface, "org.freedesktop.DBus.Properties") && !strcmp(member, "Get")) {
                DBusMessageIter it;
                const char *piface = NULL, *pname = NULL;
                dbus_message_iter_init(msg, &it);
                dbus_message_iter_get_basic(&it, &piface);
                dbus_message_iter_next(&it);
                dbus_message_iter_get_basic(&it, &pname);
                dbus_uint32_t val = 0;
                int known = 1;
                if (pname && !strcmp(pname, "version"))
                    val = 4;
                else if (pname && !strcmp(pname, "AvailableSourceTypes"))
                    val = 3;
                else if (pname && !strcmp(pname, "AvailableCursorModes"))
                    val = 2;
                else
                    known = 0;
                if (known) {
                    DBusMessage *reply = dbus_message_new_method_return(msg);
                    DBusMessageIter rit, var;
                    dbus_message_iter_init_append(reply, &rit);
                    dbus_message_iter_open_container(&rit, DBUS_TYPE_VARIANT, "u", &var);
                    dbus_message_iter_append_basic(&var, DBUS_TYPE_UINT32, &val);
                    dbus_message_iter_close_container(&rit, &var);
                    dbus_connection_send(conn, reply, NULL);
                    dbus_message_unref(reply);
                } else {
                    DBusMessage *reply = dbus_message_new_error(msg, DBUS_ERROR_UNKNOWN_PROPERTY, "unknown property");
                    dbus_connection_send(conn, reply, NULL);
                    dbus_message_unref(reply);
                }
            } else if (!strcmp(iface, "org.freedesktop.DBus.Properties") && !strcmp(member, "GetAll")) {
                DBusMessage *reply = dbus_message_new_method_return(msg);
                DBusMessageIter rit, dict;
                dbus_message_iter_init_append(reply, &rit);
                dbus_message_iter_open_container(&rit, DBUS_TYPE_ARRAY, "{sv}", &dict);
                append_prop_u32(&dict, "version", 4);
                append_prop_u32(&dict, "AvailableSourceTypes", 3);
                append_prop_u32(&dict, "AvailableCursorModes", 2);
                dbus_message_iter_close_container(&rit, &dict);
                dbus_connection_send(conn, reply, NULL);
                dbus_message_unref(reply);
            } else if (!strcmp(iface, "org.freedesktop.portal.ScreenCast") && !strcmp(member, "CreateSession")) {
                char handle_tok[64] = "cs1";
                char session_tok[64] = "s1";
                DBusMessageIter it;
                if (dbus_message_iter_init(msg, &it)) {
                    extract_token(&it, "handle_token", handle_tok, sizeof(handle_tok));
                    extract_token(&it, "session_handle_token", session_tok, sizeof(session_tok));
                }
                char req_path[256];
                build_request_path(req_path, sizeof(req_path), sender, handle_tok);
                char clean[128];
                size_t j = 0;
                for (size_t i = 0; sender && sender[i] && j + 1 < sizeof(clean); ++i) {
                    if (sender[i] == ':')
                        continue;
                    clean[j++] = (sender[i] == '.' || sender[i] == '-') ? '_' : sender[i];
                }
                clean[j] = '\0';
                snprintf(g_session_path, sizeof(g_session_path),
                         "/org/freedesktop/portal/desktop/session/%s/%s", clean, session_tok);
                snprintf(g_client_name, sizeof(g_client_name), "%s", sender ? sender : "");
                send_handle_reply(conn, msg, req_path);
                dbus_connection_flush(conn);
                emit_response(conn, req_path, sender, 0, g_session_path, 0);
            } else if (!strcmp(iface, "org.freedesktop.portal.ScreenCast") && !strcmp(member, "SelectSources")) {
                char handle_tok[64] = "ss1";
                DBusMessageIter it;
                if (dbus_message_iter_init(msg, &it) && dbus_message_iter_next(&it))
                    extract_token(&it, "handle_token", handle_tok, sizeof(handle_tok));
                char req_path[256];
                build_request_path(req_path, sizeof(req_path), sender, handle_tok);
                send_handle_reply(conn, msg, req_path);
                dbus_connection_flush(conn);
                emit_response(conn, req_path, sender, 0, NULL, 0);
            } else if (!strcmp(iface, "org.freedesktop.portal.ScreenCast") && !strcmp(member, "Start")) {
                char handle_tok[64] = "st1";
                DBusMessageIter it;
                if (dbus_message_iter_init(msg, &it) && dbus_message_iter_next(&it) && dbus_message_iter_next(&it))
                    extract_token(&it, "handle_token", handle_tok, sizeof(handle_tok));
                char req_path[256];
                build_request_path(req_path, sizeof(req_path), sender, handle_tok);
                send_handle_reply(conn, msg, req_path);
                dbus_connection_flush(conn);
                if (g_refuse) {
                    emit_response(conn, req_path, sender, 1, NULL, 0);
                } else {
                    emit_response(conn, req_path, sender, 0, NULL, 1);
                }
            } else if (!strcmp(iface, "org.freedesktop.portal.ScreenCast") && !strcmp(member, "OpenPipeWireRemote")) {
                int pw_fd = connect_pipewire();
                if (pw_fd < 0) {
                    DBusMessage *reply = dbus_message_new_error(msg, DBUS_ERROR_FAILED, "pipewire unavailable");
                    dbus_connection_send(conn, reply, NULL);
                    dbus_message_unref(reply);
                } else {
                    DBusMessage *reply = dbus_message_new_method_return(msg);
                    DBusMessageIter rit;
                    dbus_message_iter_init_append(reply, &rit);
                    dbus_message_iter_append_basic(&rit, DBUS_TYPE_UNIX_FD, &pw_fd);
                    dbus_connection_send(conn, reply, NULL);
                    dbus_message_unref(reply);
                    close(pw_fd);
                }
            } else if (!strcmp(iface, "org.freedesktop.portal.Session") && !strcmp(member, "Close")) {
                g_session_path[0] = '\0';
                DBusMessage *reply = dbus_message_new_method_return(msg);
                dbus_connection_send(conn, reply, NULL);
                dbus_message_unref(reply);
            } else {
                DBusMessage *reply = dbus_message_new_error(msg, DBUS_ERROR_UNKNOWN_METHOD, "unsupported");
                dbus_connection_send(conn, reply, NULL);
                dbus_message_unref(reply);
            }
            dbus_connection_flush(conn);
            dbus_message_unref(msg);
        }
    }
    return 0;
}
