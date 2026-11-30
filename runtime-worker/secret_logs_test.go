package main

import (
	"bytes"
	"os"
	"path/filepath"
	"testing"
)

type acknowledgedLog struct {
	bytes.Buffer
	ready string
}

func (log *acknowledgedLog) Write(chunk []byte) (int, error) {
	if log.Len() == 0 {
		if err := os.WriteFile(log.ready, nil, 0600); err != nil {
			return 0, err
		}
	}
	return log.Buffer.Write(chunk)
}

func TestGrantedSecretMaskedInRetainedAndStreamedLogs(t *testing.T) {
	t.Setenv("JAZYK_SECRET_KEYS", `["RUNTIME_HELPER_FIXTURE_SECRET"]`)
	t.Setenv("RUNTIME_HELPER_FIXTURE_SECRET", "fixture-secret-value")
	root := t.TempDir()
	stream := &acknowledgedLog{ready: filepath.Join(root, "stream-ready")}
	// Wait for the first streamed bytes before printing the rest of the value.
	input := task(`printf '%s' 'before the granted credential: fixture-secret-'
while [ ! -f stream-ready ]; do sleep 0.01; done
printf '%s' 'value after'`)
	result := execute(input, root, stream, make(chan os.Signal))
	if result.Status != "succeeded" {
		t.Fatalf("fixture command did not succeed: %s, %s", result.Status, result.Error)
	}
	expected := "before the granted credential: [REDACTED] after"
	if result.Log != expected || stream.String() != expected {
		t.Fatal("retained and streamed logs must both redact the split value")
	}
}
