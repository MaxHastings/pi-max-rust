// The app owns the result until pm_free. Requests and results are UTF-8 JSON.
char * _Nonnull pm_call(const char * _Nonnull request);
void pm_free(char * _Nonnull result);
