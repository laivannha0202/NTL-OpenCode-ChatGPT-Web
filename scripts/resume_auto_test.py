#!/usr/bin/env python3
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

import resume_auto as auto
from live_v622 import Blocked, create_repo, git


class Resume(unittest.TestCase):
    def setUp(self):
        self.initial = dict(profile_alias='a', browser_running=False, mcp_candidate_transport=False)
        self.tunnel = dict(lease=dict(ownership='NONE', sessions=0), running=False, configured=True)
        self.issues = ['TUNNEL_CANDIDATE_UNVERIFIED']

    def decide(self):
        return auto.decision(self.issues, self.initial, 'a', self.tunnel)

    def test_cold_requires_no_process_and_configured_transport(self):
        self.assertEqual(self.decide(), 'COLD')
        self.tunnel['configured'] = False
        with self.assertRaises(Blocked):
            self.decide()
        self.tunnel.update(configured=True, running=True)
        for owner in ['BORROWED', 'MANAGED', 'NONE']:
            self.tunnel['lease']['ownership'] = owner
            with self.assertRaises(Blocked):
                self.decide()

    def test_ready_does_not_override_identity_or_busy_checks(self):
        self.issues = []
        with self.assertRaises(Blocked):
            self.decide()
        self.initial['mcp_candidate_transport'] = True
        self.tunnel.update(running=True, ready=True, other_build=False, lease=dict(ownership='MANAGED', sessions=0))
        self.assertEqual(self.decide(), 'READY')
        for obj, changes in [(self.initial, {'profile_alias':'b'}), (self.initial, {'browser_running':True}),
                             (self.tunnel['lease'], {'sessions':1}), (self.tunnel['lease'], {'sessions':False})]:
            with patch.dict(obj, changes), self.assertRaises(Blocked):
                self.decide()
        self.issues = ['PROFILE_BUSY_OR_DELIVERY_UNKNOWN']
        with self.assertRaises(Blocked):
            self.decide()

    def test_no_private_or_modified_data_in_resume_fixture(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp).resolve()
            repo = create_repo(SimpleNamespace(folder=folder, case='ui'), 1)
            prior = {'repos': {'repo-1':git(repo,'rev-parse','HEAD')}}
            self.assertEqual(auto.fixture(folder, prior), repo)
            (repo/'.git/info').mkdir(exist_ok=True)
            (repo/'.git/info/exclude').write_text('note\n')
            (repo/'note').write_text('not part of the synthetic fixture')
            with self.assertRaises(Blocked):
                auto.fixture(folder, prior)
            (repo/'note').unlink()
            (repo/'ghi-chu.txt').write_text('not a fixture nonce')
            git(repo,'commit','-qam','Changed fixture')
            prior['repos']['repo-1'] = git(repo,'rev-parse','HEAD')
            with self.assertRaises(Blocked):
                auto.fixture(folder, prior)


if __name__ == '__main__':
    unittest.main()
