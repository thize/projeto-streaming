import datetime as dt
import unittest
from device_build import development, settings

class DeviceBuildTest(unittest.TestCase):
    def setUp(self):
        self.now = dt.datetime(2026, 6, 1)
        self.p = dict(TeamIdentifier=["TEAM000001"], Platform=["iOS"],
                      ApplicationIdentifierPrefix=["PREFIX0001"], UUID="00000000-0000-4000-a000-000000000001",
                      CreationDate=dt.datetime(2026,1,1), ExpirationDate=dt.datetime(2027,1,1),
                      ProvisionedDevices=["fixture"], Entitlements={
                          "application-identifier":"PREFIX0001.*",
                          "com.apple.developer.team-identifier":"TEAM000001", "get-task-allow":True})

    def test_identity_scope(self):
        for suffix in ["*", "local.*", "local.stream.*", "local.stream.mobile"]:
            self.p["Entitlements"]["application-identifier"]="PREFIX0001."+suffix
            self.assertTrue(development(self.p,self.now))
        for invalid in ["OTHER.*","PREFIX0001.local.stream.desktop","PREFIX0001.local.other.*","PREFIX0001."]:
            self.p["Entitlements"]["application-identifier"]=invalid
            self.assertFalse(development(self.p,self.now))

    def test_excludes_other_platforms_and_distribution(self):
        for change in [dict(Platform=["OSX"]),dict(ProvisionedDevices=[]),dict(ProvisionsAllDevices=True),
                       dict(TeamIdentifier=["TEAM000002"]),dict(ExpirationDate=self.now),
                       dict(CreationDate=dt.datetime(2030,1,1))]:
            self.assertFalse(development(self.p | change,self.now))
        self.p["Entitlements"]["get-task-allow"]=False
        self.assertFalse(development(self.p,self.now))

    def test_manual_build(self):
        self.assertIn("CODE_SIGN_STYLE=Manual",settings(self.p))
        self.assertIn("PROVISIONING_PROFILE_SPECIFIER="+self.p["UUID"].upper(),settings(self.p))

    def test_xcode_managed_build(self):
        managed = self.p | dict(IsXcodeManaged=True)
        cfg = settings(managed)
        self.assertIn("CODE_SIGN_STYLE=Automatic", cfg)
        self.assertIn("CODE_SIGN_IDENTITY=Apple Development", cfg)
        self.assertIn("DEVELOPMENT_TEAM=TEAM000001", cfg)
        self.assertFalse(any(item.startswith("PROVISIONING_PROFILE_SPECIFIER=") for item in cfg))

if __name__=="__main__":
    unittest.main()
