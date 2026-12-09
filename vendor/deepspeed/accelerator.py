class _StubAccelerator:
    communication_backend_name_value = "gloo"

    def communication_backend_name(self):
        return self.communication_backend_name_value


def get_accelerator():
    return _StubAccelerator()
