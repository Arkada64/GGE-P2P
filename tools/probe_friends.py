import ctypes, os, sys

DLL = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "native", "steam_api64.dll")
os.chdir(os.path.dirname(os.path.abspath(__file__)))
open("steam_appid.txt", "w").write("243800\n")

s = ctypes.CDLL(DLL)
s.SteamAPI_Init.restype = ctypes.c_bool
ok = s.SteamAPI_Init()
print("init:", ok)
if not ok:
    sys.exit(1)

s.SteamAPI_SteamFriends_v017.restype = ctypes.c_void_p
iface = s.SteamAPI_SteamFriends_v017()
print("friends iface:", hex(iface or 0))

EFriendFlagImmediate = 0x04
cnt = s.SteamAPI_ISteamFriends_GetFriendCount
cnt.argtypes = [ctypes.c_void_p, ctypes.c_int]
cnt.restype = ctypes.c_int
n = cnt(iface, EFriendFlagImmediate)
print("friend count:", n)

name = s.SteamAPI_ISteamFriends_GetFriendPersonaName
name.argtypes = [ctypes.c_void_p, ctypes.c_uint64]
name.restype = ctypes.c_char_p

class FriendGameInfo(ctypes.Structure):
    _fields_ = [
        ("game_id", ctypes.c_uint64),
        ("game_ip", ctypes.c_uint32),
        ("game_port", ctypes.c_uint16),
        ("query_port", ctypes.c_uint16),
        ("lobby", ctypes.c_uint64),
    ]

played = s.SteamAPI_ISteamFriends_GetFriendGamePlayed
played.argtypes = [ctypes.c_void_p, ctypes.c_uint64, ctypes.POINTER(FriendGameInfo)]
played.restype = ctypes.c_bool

def plausible(v):
    return 76561197960265728 < v < 76561210000000000

# CSteamID comes back in RAX: the sret variant crashed by dereferencing the
# out-pointer as `this`, so the 3-argument form is the correct one.
byA = s.SteamAPI_ISteamFriends_GetFriendByIndex
byA.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_int]
byA.restype = ctypes.c_uint64

first = byA(iface, 0, EFriendFlagImmediate)
print("first friend value:", hex(first), "plausible:", plausible(first))

print("\n idx | steamid64        | name / game")
playing = []
for i in range(n):
    sid = byA(iface, i, EFriendFlagImmediate)
    nm = name(iface, sid) if sid else b"?"
    info = FriendGameInfo()
    has = played(iface, sid, ctypes.byref(info)) if sid else False
    app = (info.game_id & 0xFFFFFF) if has else 0
    if app == 243800:
        playing.append((sid, nm))
    if i < 8 or app == 243800:
        print(f"{i:4} | {sid:016x} | {nm.decode('utf-8','replace')!r} in_game={bool(has)} app={app}")

print("\nplausible ids:", sum(1 for i in range(n) if plausible(byA(iface, i, EFriendFlagImmediate))))
print("friends in THIS game now:", [(s_, nm.decode('utf-8','replace')) for s_, nm in playing])
